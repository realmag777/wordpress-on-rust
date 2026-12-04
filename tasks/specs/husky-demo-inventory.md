# HUSKY demo site: inventory (wprust-implement, step 1 "research")

Site: local Docker copy of **demo.products-filter.com** (owner's Duplicator package from 2026-09-18), compose
project `husky-demo` (`resources/implementation/husky-demo/docker-compose.yml`), front http://127.0.0.1:8270,
admin path `/always-win` (Rename WP Login). Date of research: 2026-10-26. Nothing on the site was changed:
only read commands were used (WP-CLI `option get`, `plugin list`, `menu item list`, `cron event list`; MariaDB
`SELECT`; `curl` GET on public URLs; reading files in `resources/implementation/husky-demo/site`).

Command shortcuts used below:

- `W` = `MSYS_NO_PATHCONV=1 docker exec husky-demo-cli-1 php -d memory_limit=1024M /usr/local/bin/wp --skip-plugins --skip-themes`
- `D` = `docker exec husky-demo-db-1 mariadb -u<user> -p<password> <db> -e` (credentials: `HUSKY_DEMO_DB_*` in `.dev-credentials`)
- `wp-reverse` was run on the child theme in `wprust-dev` with output to `/tmp` in the container (no project file written).

---

## 1. Versions

| Item | Value | Source |
|---|---|---|
| WordPress | 7.1.1 (db_version 61833) | `W core version`; `wp-includes/version.php` |
| PHP needed | WP core 7.4+; WC 11.1 7.4+; HUSKY/FOX/BEAR/WOOT 7.4+. Docker runs PHP 8.3.36 without errors on the crawled pages | `wp-includes/version.php`, plugin headers |
| MySQL | WP minimum 5.5.5; Docker uses MariaDB 11; DB size 312 MB (see 2.9) | `information_schema` |
| Theme | `storefront-child` 1.0.0 ("Storefront WOOF Theme") on parent `storefront` 4.6.1 | `W theme list` |
| Other themes | twentytwentythree/four/five, inactive | `W theme list` |
| Permalinks | `/%postname%/`; WC bases `product`, `product-category`, `product-tag`, attribute base empty, verbose page rules on | `W option get permalink_structure / woocommerce_permalinks` |
| Front page | static page 2048 "All demo sites for HUSKY"; no posts page | `show_on_front=page`, `page_on_front=2048` |
| Site title | "HUSKY Products Filter demo"; tagline "HUSKY Products Filter – flexible and easy professional filter for products in your woocommerce store [former WOOF]" | `blogname`, `blogdescription` |
| Language / TZ | en_US (WPLANG empty), timezone empty (UTC offset) | options |

### 1.1 Plugins (38 active, 11 inactive), from `W plugin list`

Legend for the WP Rust column: **core** = WP Rust core covers it; **shop / filter / currency / bulk** =
the planned WP Rust plugins (phase 2 steps 5–8); **port** = needs a small WP Rust plugin or theme feature;
**drop** = not needed.

| Plugin | Version (update) | Status | Used for on THIS site | WP Rust |
|---|---|---|---|---|
| woocommerce | 11.1.0 (11.2.1) | active | Catalog of 48 external (affiliate) products, cart/checkout/account pages, 6 test orders | **shop** |
| woocommerce-products-filter (HUSKY, premium build) | 3.4.5 | active | The product of the demo: sidebar widgets, `[woof]` shortcodes on ~18 pages, SEO filter URLs `/shop/swoof/...` | **filter** (simple; most HUSKY extras have no equivalent, see 9) |
| woocommerce-products-filter_3.4.4 / _3.4.1 (3.4.0) / _338 (3.3.8) / _w (3.3.9) | old copies | inactive | Nothing (old versions kept in the folder) | drop |
| woocommerce-currency-switcher (FOX, free build) | 1.5.3 (1.5.6) | active | 2 currencies USD (base) + EUR 0.9511; price wrappers `woocs_price_code`; no visible switcher on front (`[woocs]` in header is commented out) | **currency** |
| woo-bulk-editor (BEAR, free build) | 1.2.3 (1.2.5); option `woobe_version`=1.1.5 | active | Admin only (bulk editing); also stores WP Rust Telegram options (`woobe_wprust_*`) | **bulk** |
| woot-products-tables | 2.0.7 | active | `[woot id=1]` table (page 1471), `[woot_drop_down id=2]` AJAX search (page 1508 and header search via theme), tables `wp_woot_*` | port or drop (no WP Rust equivalent planned) |
| woot-attachments / woot-compare / woot-favourites | 1.0.3 / 1.0.2 / 1.0.2 | active | WOOT add-ons; assets on every page; `woot_attachments` meta on 2 products | drop (or port with WOOT) |
| elementor | 4.2.4 (4.3.5) | active | One page `/elementor/` (1867) + Default Kit (1866) | drop, rebuild page as a normal product grid |
| essential-addons-for-elementor-lite | 6.8.4 (6.8.7) | active | Product Grid widget (list layout, 100 products) on page 1867; `_eael_post_view_count` meta | drop |
| js_composer (WPBakery) | 8.5 | active | Page 1881 (`[vc_row][recent_products per_page=100]`) and wrapper on page 1121 | drop, rebuild as plain content |
| custom-post-type-ui | 1.19.3 | active | Registers taxonomies `locations` and `brand` for products (definitions in 2.2) | **core** (site-level taxonomies, phase 2 step 4) |
| taxonomy-chain-menu (owner's) | 2.0.9 | active | `[taxonomy_chain_menu]` on page 1524 and in a sidebar text widget | port (small) or drop |
| inpost-gallery (owner's) | 2.1.5 | active | `[inpost_fancy]` image gallery on pages 244 and 1401; `inpost_gallery_data` meta | drop (core gallery) |
| pretty-link | 4.0.15 (4.0.18) | active | One 301 link `/spring-spain-clothes-xxl-size` → `/shop/swoof/locations-spain/season-spring/size-xxl/` (11 138 clicks) | **core** redirect manager |
| cookie-notice | 3.1.10 (3.1.17) | active | Cookie banner (hidden for bots, so not in curl output) | port (small theme/plugin feature) or core |
| easy-google-fonts | 2.0.4 | active | Font control "WOOF H4" → Google font Yesteryear for h4 | drop (theme CSS) |
| urvanov-syntax-highlighter | 2.9.1 (2.9.2) | active | Highlights `<pre class="lang:php">` code on page 1524 | drop (static CSS or core code block) |
| shortcode-addons | 3.2.5 | active | No usage found (`wp_oxi_div_list` empty, no shortcodes in content) | drop |
| show-widget-by-logic | 1.0.0 | active | Per-widget conditions (`is_shop()`, `is_page(1471)` …) on all sidebar widgets | **core**/theme: widget visibility rules needed |
| widget-clone, classic-widgets, classic-editor, disable-gutenberg, add-admin-css, html-editor-syntax-highlighter, export-media-with-selected-content, error-log-monitor | various | active | Admin conveniences | drop (core admin) |
| disable-comments | 2.9.0 (2.9.1) | active | Comments off for post, page, attachment, product, essential_grid → product reviews tab is hidden although 35 reviews exist | core setting |
| disable-embeds, disable-emojis, disable-json-api, eazy-xmlrpc-pingback-disable | various | active | Hardening / speed (REST returns 401, xmlrpc 405) | core (no such endpoints) |
| rename-wp-login | 2.6.0 | active | Login at `/always-win` (`rwl_page`) | core (admin path is configurable) |
| limit-login-attempts-reloaded | 3.3.9 (3.3.10) | active | 1 allowed retry, 3600 s lockout | core login throttle |
| duplicator | 5.0.2 (5.0.6) | active | Package/backup tool (made this copy) | drop (core snapshots) |
| woocommerce-legacy-rest-api | 1.0.5 (1.0.6) | active | No API keys, no webhooks (`wp_woocommerce_api_keys` = 0) | drop |
| wprust (owner's WP→Telegram plugin) | 1.0.5 | inactive | Left 8 pages (2093–2104), 11 `wp_wprust_*` tables, `woobe_wprust_*` options, `_wprust_*` meta on 1 product | drop (native in WP Rust `telegram-shop`) |
| akismet, hello, site-closed, which-template, widget-logic, yith-infinite-scrolling | various | inactive | nothing | drop |

Leftovers of removed plugins (tables/options only, no code): Yoast SEO 25.4 (`wp_yoast_*`, `wpseo*`),
WP Statistics (`wp_statistics_*`), Essential Grid (CPT `essential_grid` with 22 items, `[ess_grid]` renders raw),
Autoptimize (`ao_cachechecker` cron, `uploads/ao_ccss`), Jetpack crons, Astra sites, Beaver Builder upload dirs.

---

## 2. Content

### 2.1 Post types (`D "SELECT post_type, post_status, COUNT(*) FROM wp_posts GROUP BY 1,2"`)

| post_type | status: count | Notes / migrate? |
|---|---|---|
| product | publish 48 | All 48 are **external/affiliate** (`product_type`=external, `_product_url` to amazon.com with `tag=realmag777sto-20`) → migrate |
| product_variation | publish 4 | Children of products 22 and 40, which are external now → orphans, drop |
| page | publish 37, private 1 | See section 3 |
| post | publish 1 ("Hello world!"), auto-draft 1 | drop or keep (in sitemap) |
| attachment | inherit 256 | 2 055 files, 121 MB in uploads (with sizes); 0 attachments have alt text |
| revision | 152 | drop |
| nav_menu_item | 28 | menu "top menu" (not rendered, see 4) |
| shop_order | wc-cancelled 3, wc-on-hold 3 (8 line items, legacy post storage, HPOS off) | test orders, contain customer data → do not migrate |
| essential_grid | publish 22 | demo items of a removed plugin → drop |
| pretty-link | 1 | → redirect |
| woot_tables | 1 | WOOT table definition (also `wp_woot_tables` rows 1–2) |
| elementor_library | 1 (Default Kit) | drop |
| dp_template 1, tt_font_control 1, custom_css 1 (empty), oembed_cache 1 | | drop |

Comments: 35 approved product reviews (`comment_type=review`), 7 order notes. Reviews are hidden on front by
disable-comments but ratings are stored (`_wc_average_rating`, `rated-N` visibility terms) → migrate reviews.

### 2.2 Taxonomies and terms (`D "SELECT taxonomy, COUNT(*), SUM(count) FROM wp_term_taxonomy GROUP BY 1"`)

| Taxonomy | Terms | Hierarchy | Terms (slug: count) |
|---|---|---|---|
| product_cat | 22 | 3 levels | clothing 48 › man 24 (hat 2, polo 2, pullover 5, shirt 7, shorts 3, trousers 4), wooman 24 (capri 5, dress 4, shift-shirt-dress 1, skater-dress 1, slip-dress 3, sport 6, t-shirt-dress 10); top-level also jacket 5, jeans 4, sweatshirt 3, t-shirts 4 › t-shirt-original 1; uncategorized 0. 21 have `thumbnail_id` |
| product_tag | 8 | flat | tag1 2, tag2 4, tag3 28, tag4 3, tag5 2, tag6 5, tag7 2, tag8 4 |
| pa_color (attr 2 "Color", select, menu_order, public) | 15 | flat | black 12, blue 12, brown 1, gray 9, green 4, maroon 2, mix-1 2, mix-2 4, mix-3 1, orange 1, pink 5, purple 1, red 4, white 8, yellow 0. Term meta `woof_sd_color` (11) and `woof_sd_color_image` (3) |
| pa_size (attr 3) | 8 | flat | xxs 10, xs 15, s 16, m 17, l 18, xl 22, xxl 15, xxxl 7 (custom `order` meta) |
| pa_season (attr 4) | 4 | flat | spring 26, summer 32, autumn 12, winter 8 (images in HUSKY settings) |
| pa_tissue_density_range (attr 5) | 10 | flat | d10 … d100 ("D10%" … "D100%"), 4–5 each; used as a terms range slider |
| pa_collection (attr 6) | 7 | flat | collection-1 … collection-7 (6, 8, 4, 2, 4, 21, 4) |
| locations (CPT UI) | 45 | 4 levels (country › city › district › sub) | USA 22 (New York › Manhattan, Washington › Arlington, Los Angeles › Beverly Hills), Great Britain 8 (London › Islington, Manchester › Blackley), Ukraine 11 (Kiev › Goloseevsk, Nikolaev › Great Koreniha, Kharkov › Shevchenkovsky, Odessa › Slobodka), Spain 7, Turkey 7, Poland 5, Germany 4 (Berlin › Spandau, Bonn › Sankt-Augustin, Munchen › Bogenhausen) |
| brand (CPT UI) | 10 | hierarchical, all top-level | converse 4, diesel 4, dockers 4, eddie-bauer 6, gucci 5, guess 4, helly-hansen 8, lacoste 3, levis 2, tommy-hilfiger 9 (SVG logos in HUSKY settings) |
| product_type | 4 | | external 48 (simple/variable/grouped 0) |
| product_visibility | 9 | | featured 2, outofstock 7, rated-2..5 |
| category / post_tag | 2 / 15 | | blog side (1 post; tags belong to essential_grid items) |
| essential_grid_category 7, nav_menu 1, action-group 2 | | | drop |

All term tables also carry `is_active`, `menu_order` / `order` term meta (taxonomy-terms-order).

CPT UI definitions (`W option get cptui_taxonomies --format=json`; no `cptui_post_types`):

| Name | Label | Object | public | hierarchical | rewrite | show_in_rest | query_var |
|---|---|---|---|---|---|---|---|
| `locations` | Locations / locations | product | true | true | true, slug default (`locations`), with_front 1, hierarchical URLs 0 | false | true |
| `brand` | Brands / Brand | product | true | true | true, slug default (`brand`), with_front 1, hierarchical URLs 0 | true | true |

Observation: `/locations/usa/` = 200, but every `/brand/<slug>/` URL listed in `wp-sitemap-taxonomies-brand-1.xml`
returns **404** (probably the WooCommerce built-in `product_brand` taxonomy, which also uses the `brand` base).
The site itself links brands only via filter URLs `/shop/swoof/brand-<slug>/`.

### 2.3 Product meta keys in use (48 products; `D "SELECT meta_key, COUNT(*) … WHERE post_type='product' GROUP BY meta_key"`)

| Key | Rows | Guessed type | Notes |
|---|---|---|---|
| `_sku` | 48 | string (unique) | sku-15 … sku-99 |
| `_regular_price` / `_price` | 48 / 50 | money (decimal, USD) | 8.99 – 291.87 |
| `_sale_price` | 21 (5 distinct non-empty) | money | `_sale_price_dates_from/_to` empty |
| `_product_url` | 48 | url | Amazon affiliate links |
| `_button_text` | 0 | string | external button uses default text |
| `_stock_status` | 48 | enum instock 43 / outofstock 7 / onbackorder 2 (incl. variations) | `_manage_stock` no/yes, `_stock` int, `_backorders` enum |
| `_weight` | 48 | decimal 1–10 (kg) | filtered by HUSKY meta slider |
| `_length` / `_width` / `_height` | 48 | decimal 5–100 | filtered on page 1179 |
| `_featured` | 23 | bool (legacy; real flag is the `featured` term, 2) | |
| `_product_attributes` | 48 | serialized array (taxonomy attributes, visible flags) | → typed attribute relations |
| `_thumbnail_id` | 48 | attachment id | |
| `_product_image_gallery` | 1 | id list | image flipper uses the first gallery image |
| `_crosssell_ids` / `_upsell_ids` | 47 | int list | |
| `_wc_average_rating` / `_wc_rating_count` / `_wc_review_count` | 48 | decimal / map / int | recompute from reviews |
| `total_sales` | 48 | int 0–3 | |
| `_tax_status`, `_tax_class`, `_virtual`, `_downloadable`, `_download_*`, `_sold_individually`, `_purchase_note`, `_default_attributes`, `_downloadable_files`, `_file_paths` | 48/various | WC defaults | taxes off |
| `_wp_old_slug` | 51 | string | old product slugs → redirects |
| `_woocs_regular_price_geo`, `_woocs_sale_price_geo`, `_woocs_price_geo_countries` | 9 | empty | FOX per-geo prices not used |
| `_yoast_wpseo_title` (2), `_metadesc` (1), `_content_score` (46), `_estimated-reading-time-minutes` (46), `_primary_*` (1) | | string | values are placeholders (`%%title%%`, "seo title") |
| `eg-*`, `eg_*` (Essential Grid, 48 each) | | empty strings | drop |
| `_eael_post_view_count` | 48 | int 1105–4614 | drop |
| `inpost_gallery_data` | 48 | serialized / `1` | drop |
| `woot_attachments` | 2 | serialized attachment list | drop or port |
| `_wprust_*`, `wprust_*` | 1 product | Telegram plugin data | drop |
| `_edit_lock`, `_edit_last`, `_product_version`, `_wpb_vc_editor_type`, `_wp_old_date`, `_visibility` | | system | drop |

### 2.4 HUSKY options (`woof_settings`, 409 KB serialized; exported with `W option get woof_settings --format=json`)

Global switches (separate options): `woof_try_ajax=0`, `woof_autosubmit=1`, `woof_show_count=1`,
`woof_show_count_dynamic=1`, `woof_hide_dynamic_empty_pos=1`, `woof_show_in_stock_only=1`, `woof_use_chosen=1`,
`woof_use_beauty_scroll=1`, `woof_set_automatically=3`, `woof_checkboxes_slide=1`, `woof_sort_terms_checked=1`,
button texts "Filter" / "Reset" (theme filter renames the start button to "Load products filter form").

Filter items in order (`items_order`), with type and settings that matter:

| # | Item | Type | Enabled | Settings |
|---|---|---|---|---|
| 1 | product_cat | checkbox | yes | label "Product Categories", toggle button, tooltip, OR logic |
| 2 | by_price | `show=3` (ion range slider) | yes | title "Price filter", step 1; ranges preset `0-5,6-10,11-20,21-30,31-i` (for drop-down mode) |
| 3 | by_backorder | checkbox | no | |
| 4 | by_text | text search | no in main form (`show=0`), but the header uses `[woof_text_filter]` | autocomplete, title/content/sku, min 3 chars, max 10 results |
| 5 | by_sku | | no | |
| 6 | pa_color | color swatches | yes | colors per term (`color.pa_color`), image swatches for mix-1/2/3, tooltip |
| 7 | brand | image (SVG logos `images_term_195…204`) | yes | label "Brands (as SVG Images)", **as radio** |
| 8 | pa_season | image (season photos, 123×80) | yes | |
| 9 | pa_collection | mselect (multi drop-down) | yes | |
| 10 | product_visibility | checkbox | no | |
| 11 | by_rating | | no | |
| 12 | locations | select_hierarchy (chained drop-downs) | yes | labels "Distributors Country+City+District^The Locations (Hierarchy drop-down)", show chain always |
| 13 | pa_size | label (buttons) | yes | |
| 14 | pa_tissue_density_range | slider over terms | yes | label "Tissue density range - terms range slider" |
| 15 | _weight | meta slider (NUMERIC) | yes | range 1^10, step 1, postfix "kg." |
| 16 | _length | meta slider (NUMERIC) | yes | range 1^100, step 5, postfix "mm." |
| 17 | product_tag | radio | yes | tooltip "Just tags!" |
| 18 | by_author | checkbox | yes | |
| 19 | query_save | | no | |
| 20 | by_instock | checkbox ("In stock") | yes | |
| 21 | by_onsales | checkbox ("On sale") | yes | |
| 22 | stock_quantity | slider 0^100 | yes | |
| 23 | product_brand | radio | not in `tax` (off) | WC built-in brands, unused |

Other settings: `per_page=12`; skins `icheck_skin=square_blue`, `overlay_skin=loading-spin`, `ion_slider_skin=round`,
`select_design=chosen`; `filter_blur=1`; `save_state_checkbox=1`; slideout defaults (right, 380×800 px);
`sections_type=tabs_checkbox` (sections off); `cache_count_data=1` (7 days), `cache_terms=1`;
`listen_catalog_visibility=1`; `custom_extensions_path=my_woo_extensions`; `js_after_ajax_done` scrolls to results;
`override_no_products` = "Where are the products?" + `[recent_products limit=3]`;
**SEO URLs** (`woof_url_request`): enabled, `page_index=1`, `index_deep=2`, rule `en_US` `/color-{any}/` →
title "Current season {pa_color} clothes", h1 "Best of {pa_color} {pa_color_title} clothes 2026", description
"Best and modern collection of {pa_color} clothes in 2026" (verified: `/shop/swoof/color-black/` prints that title,
description and a self canonical); `slug_alias` has 26 562 empty entries; quick search indexes
locations, pa_collection, pa_color, pa_size, pa_tissue_density_range, product_cat, product_tag.

Extensions loaded on the front (from enqueued assets on `/shop/`): by_author, by_backorder, by_instock,
by_onsales, by_sku, by_text, color, front_builder, image, label, meta_filter (slider), query_save, quick_search,
sections, select_hierarchy, select_radio_check, slideout, slider, smart_designer, step_filer, stock_quantity,
url_request, plus custom templates from `wp-content/my_woo_extensions/` (tpl_1, tpl_essential, tpl_woo_table,
tpl_go_portfolio, color_2, image_2, meta_range, stat). Front builder: 1 saved filter "My HUSKY Filter"
(`wp_woof_front_builder`), demo table `wp_woof_front_builder_demo` 26 566 rows; smart designer presets 11 rows.

### 2.5 FOX options (`W option get woocs --format=json` and `woocs_*`)

| Currency | Rate | Symbol | Position | Decimals | Flag |
|---|---|---|---|---|---|
| USD (base, `is_etalon`) | 1 | $ | right (e.g. "68.00$") | 2 | uploads/2018/09/United_States_of_America.png |
| EUR | 0.9510999917984 | € | left_space | 2 | uploads/2018/09/Europe.png |

`woocs_welcome_currency=USD`, `woocs_is_multiple_allowed=1` (pay in the selected currency),
aggregator `yahoo`, auto-update rates off (`woocs_rates_wpcron` empty), `woocs_storage=woocs_session`,
`woocs_show_flags=1`, `woocs_drop_down_view=no`, `woocs_shop_is_cached=1`, `woocs_show_approximate_amount=1`,
GeoIP and geo rules off, payment rules off. WooCommerce base currency USD, `woocommerce_currency_pos=left`,
2 decimals, taxes off, default country GB, guest checkout on, registration on my-account off.
No visible currency switcher on the crawled pages (the `[woocs]` call in `inc/header-menu1.php` is commented out).

### 2.6 BEAR / WOOT options

- BEAR: `woobe_options_0/1`, `woobe_profiles_1`, `woobe_meta_fields` (534 B), `woobe_shop_manager_visibility`,
  history tables `wp_woobe_history*` → admin state only; nothing to migrate except maybe the meta-field list.
- WOOT: `woot_settings` (columns for compare/favourites/cart/upsells...), tables `wp_woot_tables` (2 tables:
  id 1 columns author/pa_color/product_cat with HUSKY as filter provider; id 2 "AJAX Search" price/pa_color/pa_size,
  orderby price desc), `wp_woot_tables_columns`, `wp_woot_vocabulary`.

### 2.7 Menus (`W menu list`, `W menu item list 33`)

WP menu "top menu" (term 33, location `primary`, 28 items) — **not rendered**: the child `header.php` does not run
`do_action('storefront_header')`, so the real navigation is hard-coded in the theme (see 4.2). Stored structure:

- Shop → /shop/
- Category example → /product-category/clothing/ › level 2 (…/man/) › level 3 (…/man/pullover/)
- Demo pages (#) › Hierarchy drop-down, Quick Search, Clothing by color only, All by images only, Products by
  width/height/length/weight, Hidden search form, Step by step filter 1, Step by step filter 2, Taxonomy range slider,
  WOOF not-widget, Template extension + HIDDEN search form, AJAX products filter (/ajax-products-filter/ → **404**),
  Custom template and search form as 1 button, Slideout, Custom marketing link (/spring-spain-clothes-l-size → **404**),
  WOOT AJAX Search, Taxonomy Chain Menu
- + Demo sites (#) › 10 000 Products perfomance (demo10k.products-filter.com), Turbo Mode (turbo.products-filter.com),
  WOOF demo site download (/?page_id=1618, private → 404)
- WOOT and WOOF → /demonstration-of-woot-and-woof-compatibility/
- More shortcodes → https://products-filter.com/codex/

### 2.8 Widgets (`W option get sidebars_widgets`, `widget_text`, `widget_woof_widget`)

Only `sidebar-1` (Storefront right sidebar) is used; header-1, footer-1..4, sidebar-woof, otw-sidebar-1 are empty.
Every widget has a "show by logic" condition:

| Order | Widget | Content | Condition |
|---|---|---|---|
| 1 | text-5 | "PHP [get_php_version], MySQL [get_mysql_version], RAM 2048MB…" notice | `is_shop()` |
| 2 | text-9 | `[woof_search_options]` (active filters) | always |
| 3 | text-8 | "Create your own filter [DEMO]" + `[woof_front_builder name="My HUSKY Filter"]` | `is_page(2005)` |
| 4 | text-2 | `[woof_quick_search …add_filters='radio:product_cat,drop-down:locations,multi-drop-down:pa_size']` | `is_page(1121)` |
| 5 | woof_widget-16 | HUSKY Products Filter, buttons top+bottom | `is_shop() OR is_page(1867) OR is_page(1881) OR is_product_category()` |
| 6 | woof_widget-18 | HUSKY filter, redirect to /shop/ | `is_single()` (product pages) |
| 7 | woof_widget-19 | HUSKY filter as one start button, redirect to page 183 | `is_page(183)` |
| 8 | woof_widget-17 | "WOOT&HUSKY", redirect to page 1471 | `is_page(1471)` |
| 9 | text-4 | button "Questions about the plugin?" → pluginus.net support forum | `!is_page(1471)` |
| 10 | text-7 | button "Smart Designer Demo" → demo-sd.products-filter.com | `!is_page(2005)` |
| 11 | text-6 | "Taxonomy Chain Menu" `[taxonomy_chain_menu … watch_view='terms']` | `!is_page(2005)` |
| 12 | woof_widget-12 | HUSKY filter | `is_page(2)` (page does not exist → never shown) |

11 more `woof_widget-*` instances sit in inactive widgets.

### 2.9 Users, database, media

- Users: 6 (2 administrator, 4 subscriber). `users_can_register=0`, default role subscriber. Author archives
  `/author/<login>/` of 2 users are listed in `wp-sitemap-users-1.xml` (login names exposed).
- DB 312 MB, of which `wp_woocommerce_sessions` 154 MB (572 225 rows) and `wp_woof_query_cache` 136 MB
  (1 471 792 rows) — caches, not content. `wp_prli_clicks` 11 140 rows (visitor IPs) — do not migrate.
  Autoload options: 762 rows, ~1 MB (mostly `woof_settings`).
- Media: 256 attachments, uploads 121 MB / 2 055 files (2013–2026 year folders + plugin dirs), 0 alt texts.
- Cron (`W cron event list`): WP/WC housekeeping, `woof_stat_wpcron` daily, Duplicator, Pretty Link license
  checks, leftover Yoast/Jetpack/Autoptimize/WP Statistics hooks. `DISABLE_WP_CRON` is set in the Docker copy.
  Action Scheduler: 1 357 + 992 pending WC actions (the child theme removes the queue runner).

---

## 3. Pages

37 published + 1 private (`D "SELECT … FROM wp_posts WHERE post_type='page'"`; contents dumped and read).
Template "Full width" = Storefront `template-fullwidth.php`; "default" = right sidebar. All URLs are `/<slug>/`.
Crawl result: every published page returns 200 (`/checkout/` 302 → cart while the cart is empty); no PHP errors.

### 3.1 WooCommerce system pages

| ID | URL | Template | Content |
|---|---|---|---|
| 4 | /shop/ | default | `[woof_slideout image_h=50 image_w=50 location=right … width='360px' height='800px']` + archive; Yoast metadesc kept in postmeta |
| 5 | /cart/ | — | `[woocommerce_cart]` |
| 6 | /checkout/ | — | `[woocommerce_checkout]` |
| 7 | /my-account/ | — | `[woocommerce_my_account]` |

### 3.2 HUSKY filter demo pages (shortcode based; each has a `.woof-notice` box that explains the shortcode)

| ID | URL | Tpl | Shortcodes (attributes) | Shows |
|---|---|---|---|---|
| 244 | /working-with-hierarchy-drop-down/ | full | `[woof by_only='none' tax_only='locations' autosubmit=1 ajax_redraw=0 is_ajax=1]` `[woof_products is_ajax=1]` + `[inpost_fancy …]` | chained drop-downs over `locations` |
| 861 | /clothing-by-color-only/ | full | `[woof sid="custom" autohide=0 price_filter=1 taxonomies=product_cat:9 tax_only='pa_color' by_only='none']` `[woof_products per_page=9 columns=3 is_ajax=1 taxonomies=product_cat:9]` | color swatches + price |
| 877 | /all-by-images-only/ | full | `[woof sid="custom" autohide=0 price_filter=1 tax_only='pa_season' by_only='none']` `[woof_products per_page=9 columns=3 is_ajax=1]` | image terms |
| 887 | /taxonomy-range-slider/ | full | `[woof sid="custom" autohide=0 price_filter=0 tax_only='pa_tissue_density_range' by_only='none']` + products | terms as range slider |
| 1003 | /woof-not-widget/ | full | `[woof sid="auto_shortcode" autohide=1]` `[woof_products per_page=9 columns=3 is_ajax=1]` | full form in content |
| 1179 | /products-by-width-height-length-weight/ | full | `[woof sid="custom" autohide=0 tax_only='none' by_only='_width,_height,_length,_weight' start_filtering_btn=1 autosubmit=0]` `[woof_products per_page=12 columns=4 is_ajax=1]` | meta sliders |
| 1300 | /hidden-search-form/ | full | `[woof start_filtering_btn=1 autohide=0]` `[woof_products]` | form behind a button |
| 1401 | /slideout/ | full | `[woof_slideout …][/woof_slideout]` `[inpost_fancy …]` `[woof_products]` | filter in slide-out panel |
| 183 | /custom-template-and-search-form-as-1-button/ | default | `[woof_products per_page=9 tpl_index="tpl_1" columns=3 is_ajax=0]` (+ widget 19) | custom list template tpl_1 |
| 1017 | /template-extension/ | default | `[woof_products_ids_prediction]` `[woof_products tpl_index="tpl_1" is_ajax=1 predict_ids_and_continue=1]` | template extension |
| 1224 | /step-by-step-filter-1/ | full | `[woof_step autosubmit=0 filter_type=1 by_step="pa_size,by_price,pa_season" images="pa_size:1918,by_price:1920,pa_season:1932" selector='.woof' img_behavior='prepend' autosubmit=1]` `[woof_products is_ajax=1 display_on_search=1]` | wizard |
| 1237 | /step-by-step-filter-2/ | full | same with `filter_type=2` | wizard variant |
| 1121 | /quick-search/ | default, WPBakery wrapper | `[woof_quick_search_results template_result='list_1' always_show_products=1 per_page=9 preload=1 template_structure='img,title,price,key_words' orderby='price-desc' header_text="My products"]` (+ widget 2 with `[woof_quick_search …]`) | client-side JSON search |
| 2005 | /filter-front-builder-demo/ | default | `[woof_products is_ajax2=1]` (+ widget 3 `[woof_front_builder]`) | build a filter on the front |
| 2011 | /filter-front-builder-demo-2/ | full | `[woof_front_builder name="My HUSKY filter 2"]` `[woof_products]` | horizontal builder |
| 211 | /tester/ | full | `[taxonomy_chain_menu2 …]` (unregistered tag → printed raw) `[woof tax_only='pa_color']` | test page, published by mistake → drop |
| 2098 | /wprust-filter/ | — | `[woof autosubmit=0 redirect="…/wprust-filter" btn_position=tb]` | filter page for the Telegram plugin |

### 3.3 Integration demo pages

| ID | URL | Tpl | Builder / shortcodes | State |
|---|---|---|---|---|
| 2048 | / (front page) | full | Plain HTML list of 12 demo links (Smart Designer, Basic, Front builder, Turbo, 10k, Elementor, WPBakery, WOOT, DIVI, Avada, Flatsome, X) | OK |
| 1867 | /elementor/ | default | **Elementor** 3.6.6 data: 1 section → EA "Product Grid" widget (list, 3 cols, 100 products, compare fields); `content-page.php` appends "(Need additional action)" link to the title | OK (renders 48 products, sidebar filter `woof_widget-16`) |
| 1881 | /wpbakery-page-builder/ | default | **WPBakery** `[vc_row][vc_column][recent_products per_page="100" columns="3" orderby="date" order="DESC"]…` | OK (48 products) |
| 898 | /woof-and-essential-grid/ | default | link button + `[woof_products tpl_index='tpl_essential' per_page=12 is_ajax=0]` | **broken**: prints raw `[ess_grid alias="woo2"]` (plugin missing) |
| 1471 | /demonstration-of-woot-and-woof-compatibility/ | default | `[woot id=1 filter_provider='woof' mode='to_json' per_page=20 skin=simple]` (+ widget 8) | OK |
| 1508 | /ajax-search-for-woocommerce/ | full | `[woot_drop_down id=2 height=700 skin=simple]` | OK |
| 1366 | /woot-remote-page/ | full | `<script src="https://demo.products-tables.com/?woot-remote-page=…">` | external script |
| 1433 | /products-from-another-site/ | full | `<script src="https://demo.products-tables.com/woot-remote.php?…">` | external script |
| 1524 | /taxonomy-chain-menu/ | full | 2× `[taxonomy_chain_menu post_type='product' exclude='89,105' taxonomy='product_cat' … chain_id='chain1']` + PHP code samples in `<pre class="lang:php">` + inline `<style>` | OK |

### 3.4 WP Rust (Telegram) plugin pages — plugin inactive

2093 /wprust-refund-policy/, 2094 /wprust-privacy-policy/, 2095 /wprust-shipping-policy/ (placeholder text);
2096 /wprust-media-casting/ `[wprust_media_casting]`, 2097 /wprust-product-details/ `[wprust_product_details]`,
2099 /wprust-variation-gallery/ `[wprust_variation_gallery]` (all three print the raw shortcode now);
2104 /wprust-thank-you/ (emoji only). All 8 are in the sitemap.

### 3.5 Private

1618 "WOOF demo site download" (private): instructions for the old Duplicator package, a Google Drive link and
demo login credentials of that package (not repeated here). Linked from the stored WP menu as `/?page_id=1618` (404 for visitors).

---

## 4. Theme

### 4.1 storefront-child files (`resources/implementation/husky-demo/site/wp-content/themes/storefront-child`)

`wp-reverse` (in `wprust-dev`, output to `/tmp/sfc.*`): 50 files, 13 PHP (1 553 lines), 3 JS, 9 CSS, 33 unique hooks,
5 shortcodes, 0 post types/taxonomies/options pages/REST/AJAX, 1 high finding (`shell_exec`).

| File | Lines | Role |
|---|---|---|
| `header.php` | 117 | Own header (does not call `storefront_header`): top bar with tagline + support/download buttons (`inc/header-menu1.php`), logo `logo.svg`, `[woof_text_filter value=search]` as the site search, `[woof_mobile]` button, menu bar with "Compatible" drop-down (`inc/header-menu2.php`), mega menu (`inc/header-menu3.php`), mobile menu (`inc/mobile-menu.php`); favicon from https://products-filter.com/favicon.png; a WP Rust banner (`https://github.com/realmag777/wordpress-on-rustexternal-assets/wprust-compatibility.png` → wordpress.org/plugins/wprust/) at the top of every page |
| `footer.php` | 51 | `storefront_footer` (credit removed) + bottom bar "© WOOF - WooCommerce Products Filter, 2015 - <year>" and 5 product logos from pluginus.net (WOOF, WOOCS, WOOBE, WOOT, WPBE) |
| `content-page.php` | 25 | Storefront page template; on page 1867 appends a link to the title |
| `custom.php` | 17 | Duplicate `storefront_site_branding()` (not included anywhere) |
| `functions.php` | 563 | See 4.3 |
| `inc/header-menu1.php` | 15 | support (pluginus.net forum) + downloads buttons (sprite.svg icons) |
| `inc/header-menu2.php` | 58 | "Compatible" list: WOOT, Taxonomy Chain Menu, Elementor, WPBakery, DIVI/Avada/Flatsome/X demos, "Make page builders… filterable" |
| `inc/header-menu3.php` | 130 | Mega menu: Home; Builder; Smart Designer; Demo pages (Creatively 7 / Reach 6 / More 5 links); Filter adaptation (category levels 1–3); Brands (10 SVG logos → `/shop/swoof/brand-<slug>/`); More demo (Smart Designer, 10k, Turbo + `[get_woo_version]` box); Codex |
| `inc/mobile-menu.php` | 82 | Same tree for mobile + Download + Support |
| `inc/sidebar-menu.php` | 58 | Unused demo category menu (`[my-sidebar-catmenu]`) |
| `style.css` | 724 | Header/menus/buttons; imports Google font Nunito and **unicons.iconscout.com** line icons; CSS vars `--blue:#477bff`, `--green:#2eca8b` |
| `css/customstyle.css` | 1 761 | Storefront overrides, product cards, sidebar, responsive |
| `css/fontello*.css`, `font/*` | | Fontello icon font (local) |
| `css/bages.css`, `css/animation.css` | 46 / 85 | badges / animations |
| `woof-skin.css` | 1 249 | HUSKY skin overrides (not enqueued by functions.php; check) |
| `js/myscripts.js` | 57 | Toggle "Compatible" menu, mobile menu open/close, sticky menu bar after 200 px scroll |
| `woof/ext/smart_designer/elements/boxtags/*` | | HUSKY Smart Designer custom element "boxtags" (PHP templates) |
| `img/brands/*.svg`, `logo.svg`, `sprite.svg`, `img/payment-icon.png` | | assets |

### 4.2 Header, footer, navigation

- Header = 3 rows: top bar (tagline left, support/download icon buttons right), middle (logo, HUSKY text search
  with autocomplete, mobile trigger), sticky menu bar (Compatible drop-down + mega menu). Everything hard-coded;
  the WP menu "top menu" is unused. Storefront header cart removed (`remove_action storefront_header_cart`).
- `storefront_product_search()` is overridden to print `[woot_drop_down id=2]` + a WOOT note, but it is not called
  because the header hook is not run.
- Footer: Storefront footer widgets are empty; custom credit bar with plugin logos.

### 4.3 functions.php features (by line)

1. L2–4: sets `$_REQUEST['site_domain']='products-filter.com'`, `support_link`, `demo_ver` (used in templates).
2. L10–18: enqueues `css/customstyle.css`, `style.css`, `css/fontello.css`, `css/bages.css`, `js/myscripts.js`.
3. L22–28: shortcode `[my-sidebar-catmenu]` (unused).
4. L32–76: shop loop changes: removes catalog ordering/pagination before the loop and re-adds result count +
   ordering; adds the product excerpt under the title (`.prod_excerpt`); adds dummy wishlist/compare buttons.
5. L83–181: "Image Flipper" class: second product image on hover (first gallery image).
6. L185–189: removes Storefront credit.
7. L193–250: shortcodes `[get_php_version]`, `[get_wp_version]`, `[get_mysql_version]` (**`shell_exec('mysql -V')`**),
   `[get_woo_version]` (versions box).
8. L210–213: dequeues `wc-cart-fragments`.
9. L215–227: overrides `storefront_site_branding()` (logo + download button).
10. L252: sale flash text "sale".
11. L256–346: Taxonomy Chain Menu filters `chain1`, `chain1-post` (labels "Wear Type|Gender|Model", WPML variants)
    and `taxonomy-chain-menu-option-data` (images/texts per level, attachment ids 1378, 1382, 983).
12. L348: `loop_shop_columns` = 3.
13. L353–366: **allows SVG uploads** (mime check bypass, no sanitizing).
14. L368–375: admin CSS for thumbnails.
15. L379–385: external products' loop button opens in a new tab.
16. L387–392: header product search → WOOT drop-down (unused, see 4.2).
17. L402–421: `woof_redraw_elements_after_ajax`: after AJAX filtering replaces `.entry-title` with
    "Looks like you like the color: <term>!" (bug: `=` instead of `==` in the taxonomy check).
18. L474–506: Elementor/WPBakery compatibility: "Found results: N" notice and `post__in` from
    `woof_products_ids_prediction` on pages 1867/1881.
19. L484–490: more/less toggle images loaded from `https://demo.products-filter.com/wp-content/uploads/2016/11/`.
20. L508–524: start button text "Load products filter form", disables `woof_husky_query_post__in`, removes
    Action Scheduler queue runner, button class `btn`.
21. L542–551: `woof_before_term_name` appends a part of the term description to term names.
22. L553–562: inline footer CSS for image terms (max-width 49%).
23. Disabled leftovers: `*_XXX`/`*_XXXX` hooks (Autoptimize HTML rewrite, plugin banners), `storefront_content_top` no-op.

### 4.4 Storefront features in use

- Layout `right-sidebar`, `storefront-align-wide`; templates default and "Full width" (19 pages).
- Customizer (`theme_mods_storefront-child`): button text color `#0063d1`, alt button background `#477bff`,
  product pagination on, sticky add-to-cart off; custom CSS post 1847 is empty.
- Storefront parent CSS (style, icons, woocommerce, brands, gutenberg-blocks), Source Sans Pro from Google Fonts.
- Breadcrumb (`woocommerce_breadcrumb`) on shop/category/product.

### 4.5 Shop / archive layout

`/shop/`, `/product-category/…`, attribute and custom taxonomy archives: H1 title, result count + ordering
(default order `price` asc), 3 columns × 12 per page, product card = image (+ flipper) / title / rating / price
(FOX wrapper) / excerpt / "Buy product" (external, new tab) / heart + shuffle icons (no function), "sale" badge,
Storefront pagination. Right sidebar: active filters, HUSKY filter widget, buttons, Taxonomy Chain Menu.
On `/shop/` there are 3 filter forms in the HTML (widget, mobile `[woof_mobile]`, slideout).

### 4.6 Product page layout

Storefront single product: gallery (zoom, photoswipe, flexslider), title, price, external "Buy product" button,
meta (SKU, categories, tags), tabs Description + Additional information (no Reviews tab — comments disabled),
related products, Storefront product pagination (prev/next). Sidebar: HUSKY widget 18 (redirect to /shop/) and
text widgets. Title format "<product> – HUSKY Products Filter demo".

---

## 5. URLs

- Permalinks `/%postname%/`; pages `/<slug>/`; post `/hello-world/`; products `/product/<slug>/`;
  categories `/product-category/<parent>/<child>/` (hierarchical); tags `/product-tag/<slug>/`;
  attributes `/color/<slug>/`, `/size/`, `/season/`, `/collection/`, `/tissue_density_range/`;
  CPT UI `/locations/<slug>/` (flat even for children), `/brand/<slug>/` (**404**, see 2.2);
  blog `/category/uncategorized/`, `/tag/<slug>/`; authors `/author/<login>/`; feeds `/feed/`.
- **HUSKY filter URLs** (indexable, `index_deep=2`): `/shop/swoof/<tax>-<term>[/<tax>-<term>]/`, e.g.
  `/shop/swoof/brand-gucci/` (10 brand links in the mega menu), `/shop/swoof/locations-spain/season-spring/size-xxl/`
  (Pretty Link target), `/shop/swoof/color-<slug>/` (SEO rule with own title/description), also under categories
  `/product-category/clothing/man/swoof/pa_size-xl/`. Plus query form `?swoof=1&pa_color=black`.
- Sitemap: WP core `wp-sitemap.xml` (`/sitemap.xml` 301 → it) with 15 parts: post 1, page 37, product 48,
  category 1, post_tag 15, product_cat 21, product_tag 8, pa_collection 7, pa_color 14, pa_season 4, pa_size 8,
  pa_tissue_density_range 10, locations 45, brand 10 (all 404), users 2. Total ≈ 231 URLs + front page.
  HUSKY filter URLs are not in the sitemap.
- Redirects in place: Pretty Link `/spring-spain-clothes-xxl-size` 301 → filter URL (1 link);
  WP old-slug redirects from `_wp_old_slug` (51 on products, 14 on essential_grid); `/sitemap.xml` → `/wp-sitemap.xml`;
  login: `/wp-login.php` 404, `/wp-admin/` 403 for guests, `/always-win` → login.
- Broken internal links: `/ajax-products-filter/` (WP menu, 404), `/spring-spain-clothes-l-size` (WP menu, 404),
  `/?page_id=1618` (private), all `/brand/<slug>/`, page 898 raw `[ess_grid]`, page 211 raw `[taxonomy_chain_menu2]`,
  3 wprust pages with raw shortcodes, widget 12 condition `is_page(2)`.
- Response times on the Docker copy: 0.4–2 s for pages, up to 6.9 s for `/product-tag/tag3/` (first hit).

## 6. SEO data

- No SEO plugin is active (Yoast 25.4 removed, data left). Pages print only `<title>` from WP (`<page> – <site>`;
  front page "<site> – <tagline>"), no meta description, **no `rel="canonical"`** on any crawled page (home, shop,
  category, product, Elementor, filter demo page), no robots meta, no Open Graph. WooCommerce prints JSON-LD on
  product pages (Product, Offer, AggregateRating, BreadcrumbList, Organization).
  Exception: HUSKY SEO rule pages (`/shop/swoof/color-<slug>/`) print title + description + self canonical.
- Yoast leftovers worth keeping: `_yoast_wpseo_metadesc` on /shop/ ("Products filter plugin for WooCommerce that
  allows your customers filter products by categories, attributes, products tags, products custom taxonomies and
  price!"), focus keywords on pages 4 and 1508, `wpseo_taxonomy_meta` focus keywords for 21 product_cat terms,
  `wp_yoast_indexable` 236 rows (11 with title, 9 with description, mostly templates/placeholders; 3 noindex).
  `wpseo_titles` templates: separator `sc-dash`, "%%title%% %%page%% %%sep%% %%sitename%%".
- robots.txt (WC virtual): disallow wc-logs, transient files, uploads, `?add-to-cart=`, `/wp-admin/` (allow admin-ajax);
  `Sitemap: /wp-sitemap.xml`. `blog_public=1`.
- Content gaps for WP Rust rules: 0 image alt texts; no `seo_title`/`seo_description` on any page/product;
  product descriptions mix English and Spanish (Amazon copies).

## 7. Integrations and externals

| What | Where | Note |
|---|---|---|
| Google Search Console verification file | `/googlec37f6c7528ba1462.html` (site root, 200) | keep as static file |
| loader.io verification | `/loaderio-038249c783a3d67828cf90575a2de01d.txt` (200) | load-test token; keep or drop |
| Amazon affiliate | `_product_url` with `tag=realmag777sto-20` on 48 products | external product type needed |
| Google Fonts | Source Sans Pro (Storefront), Nunito (child `style.css` @import), Yesteryear (Easy Google Fonts), WOOT skin imports Nunito | self-host in WP Rust (CSP) |
| unicons.iconscout.com | `@import` in child `style.css` (`uil` icons in menus) | self-host |
| products-filter.com / pluginus.net | favicon, footer plugin logos (`pluginus.net/wp-content/representations/*.png`), more/less images (demo.products-filter.com), overlay bg image (dev.products-filter.com), support/codex/download links | external images |
| wprust.com | banner image on every page | |
| demo.products-tables.com | remote `<script>` on pages 1366 and 1433 | third-party script, needs owner consent (CSP) |
| Other demo domains | demo-sd, turbo, demo10k, demo-divi/avada/flatsome/x .products-filter.com | links only |
| Analytics | none found in HTML (no gtag/GTM/Matomo/Clarity); WC order attribution (sourcebuster.js) on; WP Statistics removed | |
| Payments / mail | No gateways in use (external products, cart not used); orders are test data; no SMTP plugin | |
| Cookie Notice | banner (bot detection on) | |
| Cron / externals | Pretty Link license checks, Elementor tracker, WC marketplace fetch | drop |

## 8. Security observations (signals only, stage-1 look)

1. Outdated active plugins (`W plugin list` update column): woocommerce 11.1.0→11.2.1, elementor 4.2.4→4.3.5,
   essential-addons 6.8.4→6.8.7, cookie-notice, disable-comments, duplicator 5.0.2→5.0.6, error-log-monitor,
   html-editor-syntax-highlighter, limit-login-attempts, pretty-link, urvanov, woocommerce-legacy-rest-api,
   FOX free 1.5.3→1.5.6, BEAR free 1.2.3→1.2.5 (owner has FOX 2.5.6 / BEAR 2.2.6 / HUSKY 3.4.7 copies).
2. Four old HUSKY copies (3.3.8, 3.3.9, 3.4.0, 3.4.4) left in `wp-content/plugins` (inactive but reachable files).
3. Duplicator leftovers in the web root: `20190515_…_installer-backup.php` (134 KB) and `dup-installer/`
   (expected in a package, must not exist on a live server); `wp-content/duplicator-backups/`.
4. Theme: `shell_exec('mysql -V')` in shortcode `[get_mysql_version]` (wp-reverse "high"); SVG uploads allowed
   without sanitizing; `$_REQUEST` used as global config; unescaped `get_search_query()` passed into a shortcode
   attribute in `header.php` (HUSKY escapes on output — verify).
5. User enumeration: author archives and login names in `wp-sitemap-users-1.xml`.
6. Private page 1618 stores demo credentials of the old package (low risk, but should not be migrated as is).
7. Hardening present: login renamed, 1 retry + 1 h lockout, REST 401, xmlrpc 405, comments off, emojis/embeds off.
8. No PHP files in uploads; only `.htaccess` in `astra-sites`, `woocommerce_uploads`, `wc-logs`. `.htaccess` in root
   is the standard WP block. No mu-plugins. `GeoIP.dat` in uploads.
9. Big cache tables (sessions 572k rows, woof query cache 1.47M rows) — DoS/size signal, do not migrate.
10. Third-party remote scripts (demo.products-tables.com) executed on 2 pages.

## 9. Transfer plan draft to WP Rust

### 9.1 Key question for the owner (before any work)

The site is a **demo of WordPress plugins** (HUSKY, WOOT, Taxonomy Chain Menu, Elementor/WPBakery compatibility).
On WP Rust these WordPress plugins and their shortcodes do not exist; the planned WP Rust product filter is
"simple, not a copy of HUSKY". So either (a) the WP Rust copy is a **demo of WP Rust's own shop + filter +
currency + bulk editor** on the same catalog (recommended), or (b) a 1:1 visual copy, which would need a large
HUSKY-feature port. The plan below assumes (a) and keeps every URL alive (rebuilt page, merge or redirect).

### 9.2 Theme

New WP Rust theme `husky-demo` (Storefront-like) per `wprust-wp-theme`: `base.html` with the 3-row header
(tagline bar, logo + product search, sticky mega menu), mega menu and mobile menu as **real menus** (`menu("primary")`,
`menu("mobile")`) built from `header-menu3.php`/`mobile-menu.php` (the stored WP menu is outdated), right sidebar
widget area `sidebar-1`, footer credit bar. Templates: `front-page`, `page`, `page-fullwidth`, `archive-product`
(3 columns, result count, ordering, card with excerpt and hover second image), `single-product` (gallery, tabs incl.
reviews if comments are enabled, related, prev/next), `taxonomy-*`, `search`, `404`. Port CSS (`customstyle.css`,
`style.css`, `bages.css`, fontello, brand SVGs) with self-hosted Nunito + unicons; drop jQuery menus → small vanilla JS
(`myscripts.js` is already vanilla). Template functions to replace `[get_woo_version]` etc. with a WP Rust version box.
Drop: Image Flipper as PHP (do it in the template), Elementor/WPBakery hooks, Autoptimize/XXX leftovers, SVG bypass.

### 9.3 WP Rust plugins needed

| Need | WP Rust piece | Notes |
|---|---|---|
| Products, external/affiliate type, attributes, categories, tags, reviews, stock flags, cart/checkout/account pages | **shop** plugin (phase 2 step 5) | must support `product_url` + button text and "open in new tab"; dimensions/weight as typed meta |
| Faceted filter: checkbox, radio, color swatch (+image swatch), image terms, label buttons, multi-select, hierarchical chained select, terms range slider, price slider, numeric meta sliders (weight/length/width/height/stock), in stock, on sale, author, text search with autocomplete, active filters block, AJAX results, SEO-friendly filter URLs with title/description templates | **product-filter** plugin (step 8, on core facets) | decide which of these the "simple" filter covers; at minimum: checkbox, radio, color, image, label, select, hierarchy, price + meta ranges, in-stock/on-sale, text search, SEO URL rule for color |
| USD + EUR with rate, symbols, positions, flags, pay in selected currency | **currency-switcher** plugin (step 6) on core currencies | site base is USD; owner rule "EUR default, UAH second" — decide whether to keep USD for this demo |
| Admin bulk edit | **bulk-editor** plugin (step 7) | admin only |
| Taxonomies `locations` (hierarchical), `brand` | **core** site-level taxonomies (step 4) | fix brand archive 404 (or redirect `/brand/*` to filter URLs) |
| Redirects (pretty link, old slugs, removed pages) | **core** redirect manager | |
| Widget visibility rules (`is_shop()` …) | core/theme widgets with conditions | or put the blocks in templates |
| Cookie notice | small theme partial or plugin | |
| Telegram | existing `telegram-shop` | replaces the inactive WP wprust plugin and its pages |

Not available and not planned: WOOT tables/AJAX search, step-by-step wizard, quick search (JSON), front builder,
smart designer, slideout, Taxonomy Chain Menu, Essential Grid templates, inpost gallery.

### 9.4 Content migration mapping

| WordPress | WP Rust |
|---|---|
| 48 products (title, slug, content, excerpt, dates, menu order) | shop products, same slugs; `seo_title`/`seo_description` generated (≤60/≤150) and reviewed |
| `_regular_price`/`_sale_price`/`_price` | Money (USD) with currency; sale dates empty |
| `_sku`, `_stock_status`, `_manage_stock`, `_stock`, `_backorders`, `_weight`, `_length`, `_width`, `_height`, `total_sales`, featured term | typed meta (string, enum, bool, int, decimal) |
| `_product_url` (+ default button text) | external product fields |
| `_product_attributes` + `pa_*` terms (5 attributes, 44 terms, order meta) | shop attributes + terms, keep `order` |
| `woof_sd_color`, `color.pa_color`, `color_img`, `images_term_*` | term meta `color` / `image` used by the filter |
| product_cat (22, thumbnails, Yoast focus kw), product_tag (8), locations (45), brand (10) | core taxonomies with parent links and term images |
| `_thumbnail_id`, `_product_image_gallery`, 256 attachments (121 MB) | media import, regenerate sizes, **write alt texts** (0 now) |
| `_crosssell_ids`, `_upsell_ids` | relations |
| 35 reviews + ratings | product reviews (recompute averages) |
| 37 pages | rebuild per 9.5; keep slugs |
| Yoast metadesc on /shop/, focus keywords | `seo_*` meta |
| HUSKY settings | filter plugin config (order, types, labels, tooltips, ranges, SEO rule) |
| FOX `woocs` | currency plugin config |
| Menus | theme menus `primary` (mega) and `mobile` from the hard-coded PHP |
| Sidebar widgets | theme widget area or template blocks with conditions |
| Users 6 (2 admin, 4 subscriber) | import with WP hashes only if needed (ask owner); otherwise create 1 admin |
| Do not migrate | orders (test, personal data), sessions, woof query cache, front-builder demo rows, pretty-link clicks (IPs), revisions, variations of external products, essential_grid, Elementor kit, Yoast/WP Statistics leftovers, Duplicator data, private page 1618 |

### 9.5 Pages: how to rebuild

| Group | Pages | Rebuild |
|---|---|---|
| System | shop, cart, checkout, my-account | shop plugin routes/pages |
| Front | 2048 | static page: list of WP Rust demo features (owner to give text) |
| Filter demos that the simple filter can show | 861 color, 877 images, 887 terms range, 1003 full form, 1179 dimensions sliders, 1300 hidden form (button), 244 hierarchy drop-down, 183/1017 list template | page + filter shortcode/block with a preset (e.g. `[product_filter only="pa_color" category="clothing"]` + product grid); new explanatory text instead of HUSKY shortcode docs |
| HUSKY-only extensions | 1224/1237 step filter, 1121 quick search, 2005/2011 front builder, 1401 slideout, 4 `[woof_slideout]` on shop | drop or implement later; until then 301 to the nearest rebuilt demo (e.g. → /shop/) — owner decides |
| Builder demos | 1867 Elementor, 1881 WPBakery | one page with a product grid (`[products limit=100]`) and the sidebar filter; or 301 → /shop/ |
| WOOT / external | 1471, 1508, 1366, 1433 | drop (301 → /shop/), or keep 1366/1433 only with owner consent for the remote script |
| Other plugins | 1524 Taxonomy Chain Menu, 898 Essential Grid (already broken) | 1524 drop or small port; 898 → 301 /shop/ |
| Test / Telegram leftovers | 211 tester, 2093–2104 wprust-* | drop (410) or replace with `telegram-shop` pages (policies) |
| Blog | Hello world!, category/tag archives | drop (410) unless the owner wants a blog |

### 9.6 URL map (keep structure)

| Old | New | Action |
|---|---|---|
| `/<page-slug>/` (kept pages) | same | none |
| `/product/<slug>/`, `/product-category/<path>/`, `/product-tag/<slug>/` | same | none (configure shop plugin bases) |
| `/color/…`, `/size/…`, `/season/…`, `/collection/…`, `/tissue_density_range/…`, `/locations/…` | same archives | keep |
| `/brand/<slug>/` (404 now) | `/brand/<slug>/` working archive | fix |
| `/shop/swoof/<tax>-<term>/…` and `/product-category/…/swoof/…` | WP Rust filter URL format | pattern 301 (needs a pattern/regex rule in the redirect manager or a compatibility route in the filter plugin); `/shop/swoof/color-<slug>/` must keep its SEO title/description (add to `seo.indexable_filters`) |
| `/spring-spain-clothes-xxl-size` | filter URL | 301 (import Pretty Link) |
| old product slugs (51 `_wp_old_slug`) | current slugs | 301 |
| dropped pages (see 9.5) | nearest page | 301, or 410 for test/leftover pages |
| `/author/<login>/`, `/hello-world/`, `/category/…`, `/tag/…`, `/feed/` | — | 410 / not exposed |
| `/wp-sitemap.xml`, `/sitemap.xml` | WP Rust sitemap index | 301 to the new index |
| `/googlec37f6c7528ba1462.html`, `/loaderio-….txt` | static files | keep |
| `/always-win` | WP Rust admin path | owner decides |

### 9.7 Risks

1. Scope: most demo pages show HUSKY-only features; a "simple" filter cannot reproduce them → owner must choose the
   demo purpose (9.1). Biggest risk of disappointment.
2. Filter URL format `/shop/swoof/...` is linked from the menu, a 301 link with 11k clicks and possibly external sites;
   losing it loses SEO → needs pattern redirects or a compatibility route.
3. External/affiliate product type must exist in the shop plugin before import.
4. Currency: base USD vs owner's EUR-first rule; FOX rate is static (no auto update).
5. Content language mix (EN/ES Amazon descriptions) and missing alt/SEO texts → WP Rust MCP refuses public content
   without `seo_title`/`seo_description`: texts must be written for 48 products + ~25 pages.
6. Third-party assets (Google Fonts, unicons, pluginus.net logos, wprust.com banner, remote WOOT scripts) vs CSP.
7. Brand archive is broken today; sitemap lists 10 dead URLs — fix rather than copy.
8. Widget logic by page ID must become template conditions; page IDs change on import.

### 9.8 Effort (after shop, filter, currency, bulk-editor plugins exist)

| Work | Estimate |
|---|---|
| Theme port (header/mega menu/mobile, archive/single/page templates, CSS, assets self-hosted, screenshots compare) | 2–3 days |
| Taxonomies + import script (products, terms, attributes, meta, media, reviews, relations) + verification | 1–1.5 days |
| Filter configuration matching HUSKY settings + SEO filter rule + compatibility redirects for `/shop/swoof/` | 1 day (more if new filter types are needed: hierarchy select, terms range slider, image/color swatches) |
| Rebuild ~12 demo pages, front page, texts and SEO fields for 48 products + pages, alt texts | 1–2 days (texts from owner or generated and reviewed) |
| Redirects, sitemap old/new compare, `wprust seo-audit`, parity screenshots, mobile | 1 day |
| **Total** | **≈ 6–8.5 working days** (plus any HUSKY-only features the owner wants ported) |

Next step per the skill: run `wp-reverse` on the owner plugin copies (`resources/owner-plugins/`) and on
`taxonomy-chain-menu`, `woot-products-tables`, `inpost-gallery`, `my_woo_extensions` if they are to be ported, then
show this plan to the owner and wait for agreement.
