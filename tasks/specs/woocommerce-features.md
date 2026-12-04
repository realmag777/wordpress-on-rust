# Shop plugin for WP Rust: WooCommerce features, reverse-engineered

Status: specification draft, 2026-10-26. No code. Owner review required before stage 1.

This document describes **what WooCommerce does** (features and behaviour) and **how a WP Rust shop
plugin should do the same** with WP Rust means (declared content types, typed meta, pipelines, Host
API). It is not a PHP rewrite plan. Facts about WooCommerce are quoted with paths relative to
`resources/wp-plugins/woocommerce/` (abbreviated `wc:`), facts about the live demo come from
http://127.0.0.1:8270 (abbreviated `live:`).

## 0. Sources and how they were read

| Source | What | Notes |
|---|---|---|
| WooCommerce code | `https://downloads.wordpress.org/plugin/woocommerce.zip`, unpacked to `resources/wp-plugins/woocommerce/` | header says `Version: 11.3.0-beta.1`, `readme.txt` says `Stable tag: 11.2.1` (the unversioned zip is the development build). Read only, never run. |
| Analyzer map | `skills/wp-reverse/tool` → `resources/wp-plugins/woocommerce.summary.json` | 3,201 PHP files, 700,131 PHP lines, 2,217 classes, 2,858 unique hooks defined, 312 REST routes, 46 custom table definitions, 0 parse errors, findings high 5 / medium 187. The full map (13.8 MB) was produced in the container at `/tmp/woocommerce.map.json` and not kept in the project. |
| Live shop | local copy of demo.products-filter.com | WooCommerce 11.1.0, WordPress 7.1.1, PHP 8.3.36, Storefront 4.6.1 + child "Storefront WOOF Theme", orders in posts (`order_datastore: WC_Order_Data_Store_CPT`, HPOS off). Read via admin screens, front pages and the WC REST API (GET only, logged in as `wprust`). Nothing was changed. |
| WP Rust | `CONSTITUTION.md` §1-9, 15; skills `wprust-concept`, `wprust-plugin`, `wprust-admin`, `wp-reverse`; `plugins/telegram-shop`; `core/src/pipelines.rs`, `core/src/server.rs`, `core/src/host.rs`; `schemas/plugin.schema.json` | used to map features onto declared roles. |

Legend for the inventory: **MUST** = first version of the plugin; **SHOULD** = soon after, the design must
leave room for it; **LATER** = separate plugin or later version; **SKIP** = WordPress-specific workaround,
legacy or not wanted.

---

## 1. Decisions this spec assumes (owner to confirm)

1. **Plugin id `shop`** (text domain `shop`). It owns the content types `product`, `product_variation`,
   `shop_order`, `shop_coupon` and the taxonomies `product_cat`, `product_tag`, `product_brand`,
   `product_shipping_class`, `pa_*`.
2. **`telegram-shop` becomes a client of `shop`.** Today it declares `product`, `shop_order` and
   `product_cat` itself (`plugins/telegram-shop/plugin.json`). Two plugins cannot declare the same type,
   so after stage 1 telegram-shop gets `requires: ["shop"]`, drops its own declarations and keeps only the
   bot. Meta keys already used by telegram-shop and by the core price stage are **kept as is**:
   `price`, `sale_price`, `sku`, `manage_stock`, `stock`, `order_status`, `order_total`
   (`core/src/pipelines.rs` reads `price` / `sale_price`). Its public MCP tools `catalog.*` move to `shop`.
3. **Classic front only.** WooCommerce cart/checkout blocks and the Store API are behaviour references,
   not things to rebuild. Pages are rendered by theme templates + template functions (+ shortcodes for
   content pages).
4. **No default REST** (constitution §23). Every route is made for a task, with a capability, input and
   closed output schema.
5. **Money** is always `Money` (decimal + currency). Order and line amounts are stored with the order
   currency. Quantities are integers (WooCommerce stores stock as a double, `wc:includes/class-wc-install.php:2064`; we do not).

### 1.1 Core prerequisites found while mapping

The plugin cannot be built cleanly without these core additions. Each is small and testable; the stage
that needs it is given.

| # | Need | Why (WooCommerce behaviour) | Stage |
|---|---|---|---|
| P1 | **Visitor session for guests**: core issues an HttpOnly, SameSite=Lax cookie (e.g. `bs_visitor`) on the first cart write, exposes `host.visitor()` (opaque id) to plugin routes, and requires a CSRF nonce for mutating requests that carry it. | WC keeps a guest session cookie `wp_woocommerce_session_<hash>` = `customer_id|expiration|expiring|hash` (`wc:includes/class-wc-session-handler.php:72,342-346`). Today plugins may set only content-type, cache-control, location and content-disposition headers (`core/src/server.rs` `plugin_response`), and CSRF is checked only when a login session exists (`gatekeep`). | 4 |
| P2 | **Atomic stock change**: `meta.add {object, key, delta, min}` that changes an int meta in one statement and fails when the result would be below `min`, returning the new value. | WC updates stock with `meta_value = meta_value - n` in SQL to avoid lost updates (`wc:includes/data-stores/class-wc-product-data-store-cpt.php:1908`). | 5 |
| P3 | **Write batch / transaction** for one plugin call: post + meta + table rows committed together (order creation, refund). | Partial orders after a crash would break totals and stock. | 5 |
| P4 | **Declared taxonomy pattern** `pa_*` registered at runtime from the plugin's own table (law 4 satisfied by declaring the pattern, not each name). | Global attributes are taxonomies named `pa_<slug>` created by the shop owner in the admin (`wc:includes/wc-attribute-functions.php:143-144`, table `woocommerce_attribute_taxonomies`). | 1 |
| P5 | **Template rendering for plugins with theme override**: `host.render("shop/cart.html", ctx)` looks in `themes/<t>/shop/` first, then `plugins/shop/templates/`. | WC templates can be overridden by `yourtheme/woocommerce/...`. | 1 |
| P6 | **Admin metabox with plugin HTML + plugin admin JS** for one content type (product data box with tabs, variations editor, order items box). | Not in the draft admin (`skills/wprust-admin/SKILL.md`: "Not in the draft: … custom metabox code, admin JS from plugins"). Until then the typed "Fields" box is used. | 3 / 6 |
| P7 | **Custom list-table columns** for content types (price, stock, SKU, order status, total). | WC product and order lists. | 6 |
| P8 | **Comments or a reviews store** in core (WP comments). Alternative: plugin table `shop_reviews` (proposed below, no core change). | Reviews are WP comments of type `review` with meta `rating`, `verified` (`wc:includes/class-wc-comments.php`). | 2 |

---

## 2. Feature inventory

### 2.1 Products

| Feature | WooCommerce evidence | Mark | Note |
|---|---|---|---|
| Simple product | `wc:includes/wc-product-functions.php:1023-1033` (`wc_get_product_types`) | MUST | |
| Variable product + variations | same; `product_variation` post type `wc:includes/class-wc-post-types.php:423` | MUST | variation = child post with its own price, stock, SKU, image, weight, dims, shipping class, tax class, description, downloadable/virtual |
| External/affiliate product (URL + button text) | same; fields `_product_url`, `_button_text` (`live:` product edit) | MUST | the whole live catalog is external |
| Grouped product (container of simple/external children) | same | SHOULD | display min–max of children, add several to cart |
| Virtual flag (no shipping) | `virtual` prop, `wc:includes/abstracts/abstract-wc-product.php` `$data` | MUST | |
| Downloadable flag, files, download limit, expiry | `downloadable`, `downloads`, `download_limit`, `download_expiry` in `$data`; handler `wc:includes/class-wc-download-handler.php` | SHOULD | bearer links `?download_file&order&email|uid&key` (`wc:includes/class-wc-download-handler.php:37,53-65`) |
| Product type stored as taxonomy `product_type` | `wc:includes/class-wc-post-types.php:66` | SKIP | typed meta `product_type` instead |
| Visibility stored as taxonomy `product_visibility` (featured, exclude-from-catalog/search, outofstock, rated-N) | `wc:includes/class-wc-post-types.php:83`; `live:` system status `product_visibility_terms` | SKIP | typed meta `catalog_visibility`, `featured`, `stock_status`, `average_rating` (indexed) |
| Catalog visibility: shop and search / shop only / search only / hidden | `wc:includes/wc-product-functions.php:1366-1369` | MUST | |
| Featured | `featured` prop | MUST | |
| Global attributes (`pa_*` taxonomies) with type, order by, archives | table `woocommerce_attribute_taxonomies` (`wc:includes/class-wc-install.php:1900-1909`) | MUST | P4 |
| Local (custom) attributes, pipe-separated values in product meta `_product_attributes` | `wc:includes/data-stores/class-wc-product-data-store-cpt.php:604-628` | MUST | json meta |
| Attribute flags: visible on product page, used for variations, position | same | MUST | |
| Default variation attributes | `_default_attributes` (`…product-data-store-cpt.php:475`) | MUST | |
| Visual attribute types (swatches) | `wc:src/Internal/ProductAttributes/VisualAttributeTermAdmin.php` | LATER | |
| Regular price, sale price | `regular_price`, `sale_price`, `price` in `$data` | MUST | `price` = active price in WC; in WP Rust `price` meta = regular (core convention) |
| Sale schedule (from/to dates) | `date_on_sale_from/to`; daily job `woocommerce_scheduled_sales` (`wc:includes/class-woocommerce.php:1757`, `wc:includes/wc-product-functions.php:869`) | MUST | |
| SKU (unique) | `sku`; lookup table `wc_product_meta_lookup.sku` (`wc:includes/class-wc-install.php:2055-2069`) | MUST | |
| GTIN/UPC/EAN/ISBN | `global_unique_id` | SHOULD | |
| Manage stock, quantity, stock status, backorders (no/notify/yes), low stock threshold | `$data`; options `wc:includes/wc-product-functions.php:1403-1420` | MUST | |
| Sold individually | `sold_individually` | MUST | |
| Weight, length, width, height (+ units setting) | `$data`; `live:` units kg / cm | MUST | |
| Shipping class (taxonomy) | `product_shipping_class` `wc:includes/class-wc-post-types.php:189` | SHOULD | used by flat rate class costs |
| Tax status (taxable/shipping/none), tax class | `$data` | MUST | with taxes |
| Up-sells, cross-sells | `upsell_ids`, `cross_sell_ids` | MUST | |
| Purchase note (shown in order + email) | `purchase_note` | SHOULD | |
| Menu order (manual sort) | `menu_order` | MUST | core `Post.menu_order` |
| Reviews allowed per product | `reviews_allowed` | MUST | |
| Gallery images | `gallery_image_ids` | MUST | |
| Brands (taxonomy `product_brand`, shortcodes) | `wc:includes/class-wc-brands.php:275,492-496` | SHOULD | the live site uses its own `brand` taxonomy (CPT UI) |
| Cost of goods (`cogs_value`), customs fields | `$data` | LATER | |
| Product CSV import/export | `woocommerce_do_ajax_product_import/export` (map `ajax`) | SHOULD | MCP-driven import is enough first |
| Product duplicate | admin action | SHOULD | |
| Point-of-sale visibility, `pos_product_visibility` taxonomy | `wc:includes/class-wc-post-types.php:227` | SKIP | |

### 2.2 Catalog (front)

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Shop page (archive of products), base page setting | option `woocommerce_shop_page_id`; `live:` `/shop/` | MUST | |
| Category and tag archives, hierarchical categories with image, description, display type | `product_cat` / `product_tag` (`wc:includes/class-wc-post-types.php:100,144`); `live:` 22 categories with images | MUST | |
| Attribute archives (`/pa_color/red/` when "archives" is on) | `attribute_public` | SHOULD | |
| Sorting: default (menu_order), popularity, rating, date, price, price-desc (+ relevance on search) | `wc:includes/wc-template-functions.php:1698-1714`, `wc:includes/class-wc-query.php:787-821` | MUST | |
| Default sort and per-page (`loop_shop_per_page` = columns × rows) | `wc:includes/class-wc-query.php:639` | MUST | `live:` 12 per page, 3 columns |
| Pagination `/shop/page/N/` | `live:` | MUST | |
| Result count "Showing 1–12 of 48 results" | `live:` | MUST | |
| Hide out-of-stock items | option `woocommerce_hide_out_of_stock_items` | MUST | |
| Product search (title, content, SKU) | WC product search; `live:` search pages | MUST | via core query engine |
| Product page: gallery with zoom/lightbox, title, price (regular struck through on sale), rating, short description, add-to-cart form (qty, variation selects), SKU, categories, tags, tabs Description / Additional information / Reviews, related, up-sells | `wc:templates/content-single-product.php:43,60`; `live:` product page | MUST | |
| Related products by shared categories and tags | `wc:includes/wc-product-functions.php:1434-1474` | MUST | |
| Cross-sells on cart page | WC cart template | MUST | |
| Breadcrumbs | `live:` `nav.woocommerce-breadcrumb` | MUST | core `breadcrumbs()` |
| Sale badge, out-of-stock label, stock text ("5 in stock") with format option | option `woocommerce_stock_format` | MUST | |
| Reviews: star rating, rating required, verified-owner label, "only verified owners may review" | `wc:includes/class-wc-comments.php:83-90,669`; `live:` settings all on | MUST | P8 or table |
| Product shortcodes (`products`, `product_page`, `add_to_cart`, `product_category`, …, `woocommerce_cart/checkout/my_account/order_tracking`) | `wc:includes/class-wc-shortcodes.php:25-48` | SHOULD | `products` and the 3 page shortcodes MUST |
| Widgets (product categories, price filter, layered nav, recently viewed…) | 16 widgets (map `widgets`) | LATER | filters belong to the HUSKY port |
| Ajax add-to-cart on archives | option `woocommerce_enable_ajax_add_to_cart`; `live:` yes | MUST | |
| Redirect to cart after add | option `woocommerce_cart_redirect_after_add` | MUST | |
| Placeholder image | option `woocommerce_placeholder_image` | MUST | |
| Store notice, "coming soon" site visibility | `class-wc-settings-site-visibility.php` | LATER | |
| Blocks (product collection, mini-cart block, cart/checkout blocks) | 193 blocks (map) | SKIP | classic templates |

### 2.3 Cart

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Guest session cookie + DB table, 48 h guest / 7 days logged-in, renewed when < 1 day left | `wc:includes/class-wc-session-handler.php:391-441`; table `woocommerce_sessions` (`wc:includes/class-wc-install.php:1877-1885`) | MUST | P1 |
| Session content: `cart`, `applied_coupons`, `chosen_shipping_methods`, `cart_totals`, `removed_cart_contents`, `order_awaiting_payment`, customer address | `wc:includes/class-wc-cart-session.php` (session keys) | MUST | |
| Persistent cart for users across devices | user meta `_woocommerce_persistent_cart_<blog>` (`…class-wc-cart-session.php:537,613`) | MUST | merge on login |
| Cart line key = md5(product, variation, attributes, item data) | `wc:includes/class-wc-cart.php:1151-1178` | MUST | same item merges quantity |
| Add / update quantity / remove / undo remove | `wc:includes/class-wc-form-handler.php:781-836` | MUST | |
| Validation on add: purchasable, in stock (minus held stock), sold individually, variation complete | `woocommerce_add_to_cart_validation`; `wc:includes/class-wc-cart.php:834-916` | MUST | |
| Mini-cart (header count + dropdown), fragments refresh | Storefront header cart | MUST | `live:` header has no mini-cart |
| Coupons applied in cart | `wc:includes/class-wc-cart.php:2096` | MUST | |
| Shipping calculator on cart page | option `woocommerce_enable_shipping_calc` | SHOULD | |
| Totals: subtotal, discounts, shipping, fees, taxes, total | `wc:includes/class-wc-cart-totals.php:154-157,896-910` | MUST | |
| Fees API (`woocommerce_cart_calculate_fees`) | `wc:includes/class-wc-cart.php:2294` | SHOULD | stage `fees` |
| Save for later, wishlist | options `cart_save_for_later_enabled`, `product_wishlist_enabled` (`live:` advanced settings, both off) | LATER | |

### 2.4 Checkout

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Billing fields (first/last name, company, country, address 1/2, city, state, postcode, phone, email), shipping fields, "ship to a different address", order notes | `wc:includes/class-wc-countries.php:917` (`get_default_address_fields`); `wc:includes/class-wc-checkout.php:321` | MUST | |
| Country/state lists and per-country address formats | `wc:i18n/countries.php`, `wc:i18n/states.php` | MUST | data files, ported as JSON |
| Selling / shipping locations (all, all except, specific) | `live:` general settings | MUST | |
| Guest checkout, login reminder, create account at checkout, generate username/password | `live:` account settings; `wc:includes/class-wc-checkout.php` | MUST | |
| Terms and conditions checkbox (page) | option `woocommerce_terms_page_id` | MUST | `live:` not set |
| Privacy policy text | `live:` account settings | MUST | |
| Payment methods BACS, cheque, COD (built-in) | `wc:includes/gateways/{bacs,cheque,cod}` | MUST | |
| PayPal Standard | `wc:includes/gateways/paypal` | LATER | own plugin; `live:` disabled |
| Saved payment tokens, add payment method | tables `woocommerce_payment_tokens*` | LATER | gateway plugins |
| Pay for order page (`order-pay`), order received page (`order-received`) | `wc:includes/class-wc-query.php:94-95`; `wc:includes/shortcodes/class-wc-shortcode-checkout.php:100-375` | MUST | |
| Nonce on checkout | `woocommerce-process_checkout` `wc:includes/class-wc-checkout.php:1406` | MUST | core CSRF |
| Hold stock for unpaid orders N minutes, auto-cancel unpaid | `wc:includes/wc-stock-functions.php:446-497`, `wc:src/Checkout/Helpers/ReserveStock.php:100-256`, `wc:includes/wc-order-functions.php:1104-1172` | MUST | |
| Checkout rate limit | option `feature_rate_limit_checkout_enabled`, `wc:src/StoreApi/Utilities/RateLimits.php` | MUST | core route `rate_limit` |
| Order attribution (UTM source) | `wc:…order-attribution` feature | LATER | |
| Address autocomplete | `live:` option off | LATER | |

### 2.5 Orders

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Statuses pending, processing, on-hold, completed, cancelled, refunded, failed | `wc:includes/wc-order-functions.php:104-115` | MUST | `checkout-draft` (`wc:src/Blocks/Domain/Services/DraftOrders.php:227`) SKIP |
| Transition hooks `order_status_{to}`, `{from}_to_{to}`, `order_status_changed` | `wc:includes/class-wc-order.php:433-478` | MUST | typed hooks |
| Payment complete → processing, or completed when no line "needs processing" (virtual+downloadable) | `wc:includes/class-wc-order.php:138-186,1871-1896` | MUST | |
| Order data: totals, addresses, payment method + title, transaction id, IP, UA, created via, customer note, date paid/completed, cart hash, flags | `wc:includes/class-wc-order.php` `$data` (lines 40-120) | MUST | |
| Item types: product line, shipping, fee, coupon, tax | `wc:includes/class-wc-order-item-*.php` | MUST | |
| Order key `wc_order_<13 random>` | `wc:includes/wc-order-functions.php:200-206` | MUST | |
| Stock reduce on processing/completed/on-hold/payment complete; restore on cancelled/pending/failed; once per order (flag) | `wc:includes/wc-stock-functions.php:124-162` | MUST | |
| Total sales counters, coupon usage counters with the same status rules | `wc:includes/wc-order-functions.php:1004-1012,1093-1099` | MUST | |
| Download permissions granted on processing/completed | `wc:includes/wc-order-functions.php:494-495` | SHOULD | |
| Order notes (private / to customer → email) | `woocommerce_new_customer_note` `wc:includes/class-wc-order.php:2119` | MUST | |
| Refunds (full/partial, per line qty/amount/tax, restock items, gateway refund when supported), fully refunded → status refunded | `wc:includes/wc-order-functions.php:559-752,915-940` | MUST | manual refunds; gateway refund via hook |
| Order actions: resend order details to customer / admin, regenerate download permissions | `live:` order edit select `wc_order_action` | MUST | |
| Manual order creation in admin | WC order edit | SHOULD | |
| Admin order list with status views and counts, search, filters, bulk status change, preview | `live:` "On hold (3)", "Cancelled (3)" | MUST | P7 for columns |
| HPOS custom order tables and sync | `live:` HPOS off | SKIP | WP Rust has one storage design |
| Fulfillments (shipments) | `wc:src/Admin/Features/Fulfillments` | LATER | |
| Order withdrawal (EU) | option `feature_order_withdrawal_enabled` (off) | LATER | |

### 2.6 Coupons

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Types percent, fixed cart, fixed product | `wc:includes/wc-coupon-functions.php:22-28` | MUST | |
| Data: code, amount, expiry, individual use, product/category includes/excludes, exclude sale items, min/max spend, email restrictions, usage limit, per-user limit, limit to X items, free shipping | `wc:includes/class-wc-coupon.php` `$data` | MUST | |
| Validation steps (exists, usage limits, expiry, min/max, products, categories, sale items, excluded, allowed emails) | `wc:includes/class-wc-discounts.php:605-1162` | MUST | |
| Sequential discounts option | `wc:includes/class-wc-discounts.php:380,443,533`; `live:` yes | MUST | |
| Fixed-cart remainder distribution | `wc:includes/class-wc-discounts.php:479-564` | MUST | |
| Usage "hold" during checkout to stop over-use | `wc:includes/data-stores/class-wc-coupon-data-store-cpt.php:612-648` | MUST | |
| Enable coupons option | `live:` `enable_coupons=yes`, 0 coupons | MUST | |

### 2.7 Shipping

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Zones (regions: country, state, continent, postcode ranges/wildcards) ordered, "rest of world" zone 0 | tables `woocommerce_shipping_zones*`, `wc:includes/class-wc-shipping-zones.php:395` | MUST | |
| Flat rate: cost formula (`[qty]`, `[cost]`, `[fee percent min max]`), class costs, per class / per order | `wc:includes/shipping/flat-rate/class-wc-shipping-flat-rate.php:77-129`, `…/includes/settings-flat-rate.php:41-100` | MUST | safe expression evaluator, no eval |
| Free shipping: requires none / coupon / min amount / either / both, ignore discounts | `wc:includes/shipping/free-shipping/class-wc-shipping-free-shipping.php:77-134` | MUST | |
| Local pickup (cost, tax status) | `wc:includes/shipping/local-pickup/class-wc-shipping-local-pickup.php` | MUST | |
| Pickup locations (blocks local pickup) | `wc:src/Blocks/Shipping/PickupLocation.php` | LATER | |
| Shipping classes | taxonomy `product_shipping_class` | SHOULD | |
| Hide other rates when free available, cost requires address, ship to billing/shipping by default | `live:` shipping settings | SHOULD | |
| Legacy methods (`legacy-*`) | `wc:includes/shipping/legacy-*` | SKIP | |
| `woocommerce_package_rates` filter | `wc:includes/class-wc-shipping.php:390` | MUST | as pipeline stage |

### 2.8 Taxes

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Enable taxes | option `woocommerce_calc_taxes`; `live:` no | MUST | off by default |
| Tax classes (standard, reduced, zero + custom) | `live:` 3 classes; table `wc_tax_rate_classes` | MUST | |
| Rates by country / state / postcodes / cities, priority, compound, applies to shipping | table `woocommerce_tax_rates` (`wc:includes/class-wc-install.php:1946-1960`), matching and sort `wc:includes/class-wc-tax.php:238-357` | MUST | one rate per priority |
| Prices entered incl/excl tax; display in shop and cart incl/excl; suffix; itemized vs single total | `live:` tax settings | MUST | |
| Tax based on shipping / billing / shop base address | option `woocommerce_tax_based_on` | MUST | |
| Shipping tax class (based on cart items or fixed) | option `woocommerce_shipping_tax_class` | MUST | |
| Round at subtotal vs per line | option `woocommerce_tax_round_at_subtotal` | MUST | |
| VAT exempt customer | `wc:includes/class-wc-cart-totals.php:141-144` | SHOULD | |
| Rates CSV import/export | WC tax screen | SHOULD | |
| Geolocation (MaxMind) for default customer address | `woocommerce_geoip_updater` cron (map) | LATER | |

### 2.9 Customers and My Account

| Feature | Evidence | Mark | Note |
|---|---|---|---|
| Role `customer`; customer data = user + billing/shipping user meta | WC roles | MUST | core users + roles.json |
| My Account endpoints: dashboard, orders, view-order, downloads, edit-address (billing/shipping), edit-account, payment-methods, lost-password, customer-logout | `wc:includes/class-wc-query.php:94-107` | MUST | payment-methods LATER |
| Login and registration forms on My Account; registration on/off; generate username/password | `wc:includes/class-wc-form-handler.php:1216-1355`; `live:` registration off | MUST | core 7.3 login/register |
| Account menu filter `woocommerce_account_menu_items` | `wc:includes/wc-account-functions.php:138` | MUST | hook |
| Guest order lookup by key + email verification after 10 minutes | `wc:includes/shortcodes/class-wc-shortcode-checkout.php:100-375,439`, `wc:src/Internal/Utilities/Users.php:81-120` | MUST | |
| Order tracking shortcode (order id + email) | `woocommerce_order_tracking` | SHOULD | |
| Personal data export/erasure (GDPR) | options `erasure_request_removes_*` | SHOULD | |

### 2.10 Emails

| Email | Recipient | Trigger (WC) | Mark |
|---|---|---|---|
| New order | admin | pending/failed/cancelled → processing/completed/on-hold (`wc:includes/emails/class-wc-email-new-order.php:43-51`) | MUST |
| Cancelled order | admin | processing/on-hold/pending → cancelled | MUST |
| Failed order | admin | pending/on-hold → failed | MUST |
| Order on-hold | customer | pending/failed/cancelled → on-hold | MUST |
| Processing order | customer | pending/failed/cancelled/on-hold → processing | MUST |
| Completed order | customer | → completed | MUST |
| Refunded order (full / partial) | customer | `order_fully_refunded` / `order_partially_refunded` | MUST |
| Customer invoice / order details | customer | manual action | MUST |
| Customer note | customer | note "to customer" | MUST |
| Cancelled order | customer | processing/on-hold → cancelled | SHOULD |
| Failed order | customer | → failed | SHOULD |
| New account, reset password | customer | account created / lost password | MUST (core mail for reset) |
| Low stock, no stock, backorder | admin (stock recipient) | `wc:includes/class-wc-emails.php:260-262`, thresholds `wc:includes/wc-stock-functions.php:254-276` | MUST |
| Payment gateway enabled | admin | `wc:includes/emails/class-wc-email-admin-payment-gateway-enabled.php` | SKIP |
| Fulfillment created/updated/deleted, review request, withdrawal, POS emails | various | LATER / SKIP |

The list is in `wc:includes/class-wc-emails.php:285-330`. Each email has: enabled, recipient (admin
emails), subject, heading, additional content, type (HTML/plain), with placeholders `{site_title}`,
`{order_number}`, `{order_date}`. Global email settings: from name/address, header image, footer text,
colours (`live:` email settings).

### 2.11 Admin screens

| Screen | Evidence | Mark |
|---|---|---|
| Products list (thumbnail, name, SKU, stock, price, categories, tags, featured star, date), filters by category/type/stock, quick edit | WC list table | MUST (P7) |
| Product edit: product data box with type select + virtual/downloadable checkboxes and tabs General, Inventory, Shipping, Linked Products, Attributes, Variations, Advanced; short description box; gallery box | `wc:includes/admin/meta-boxes/class-wc-meta-box-product-data.php:77-117`; `live:` tab classes and field ids `_regular_price _sale_price _sale_price_dates_from/to _sku _global_unique_id _manage_stock _stock _low_stock_amount _sold_individually _weight _product_url _button_text _purchase_note _virtual _downloadable _download_limit _download_expiry` | MUST (P6) |
| Categories (with thumbnail, display type), tags, attributes screen + terms, shipping classes | WC admin | MUST |
| Orders list (views by status, search, bulk actions, preview) and order edit (general/billing/shipping, items with add/remove/recalculate, refund, notes, actions, downloads) | `live:` order edit boxes `woocommerce-order-data`, `-items`, `-notes`, `-actions`, `-downloads`, `-source-data` | MUST (P6, P7) |
| Coupons list and edit (tabs General, Usage restriction, Usage limits) | WC admin | MUST |
| Customers list | WC admin (React) | SHOULD (plain list table) |
| Settings tabs: General, Products, Tax, Shipping, Payments, Accounts & Privacy, Emails, Advanced (+ Integration, Site visibility, Point of sale) | `wc:includes/admin/settings/` | MUST for the first 8; others SKIP |
| Status (system status, tools, logs, scheduled actions) | WC admin | SKIP (core has its own) |
| Reports / Analytics (wc-admin React, lookup tables `wc_order_stats`, `wc_order_product_lookup`, …) | map `database.tables` | SHOULD: basic sales report (orders, revenue, top products by period) |
| Marketing, Extensions, Home onboarding, inbox notes, tracker | WC admin | SKIP |

### 2.12 REST API surface (reference only)

WooCommerce registers 312 routes (map `rest`): `wc/v3` (products, variations, attributes + terms,
categories, tags, brands, shipping classes, reviews, orders, order notes, refunds, coupons, customers,
customer downloads, taxes, tax classes, shipping zones + locations + methods, payment gateways,
settings, system status, reports, webhooks, data/countries/currencies; `wc:includes/rest-api/Controllers/Version3/`),
the Store API for the block cart/checkout (`wc:src/StoreApi/Routes/V1/`: Cart, CartAddItem,
CartApplyCoupon, CartSelectShippingRate, CartUpdateCustomer, Checkout, CheckoutOrder, Products,
ProductCollectionData, …), `wc-admin` analytics and email editor routes. **WP Rust has no default
REST.** The routes we do need are listed in §3.8; agents use MCP tools (§3.9). The `wc/v3` resource
shapes are a good reference for MCP tool outputs.

### 2.13 Hooks third parties rely on most (reference for our hooks and stages)

| WooCommerce hook (kind, location) | Used for | WP Rust |
|---|---|---|
| `woocommerce_product_get_price` and other `woocommerce_product_get_<prop>` (dynamic, `wc:includes/abstracts/abstract-wc-data.php`) | dynamic prices (currency, roles, B2B) | `price` pipeline, stage `rules` / `currency_conversion` |
| `woocommerce_get_price_html` (filter, `wc:includes/abstracts/abstract-wc-product.php:2149`) | price markup | core filter `product_price_display` + template fn `price_html` |
| `woocommerce_is_purchasable`, `woocommerce_variation_is_purchasable` (`…abstract-wc-product.php:1875`, `…class-wc-product-variation.php:648`) | catalog mode, restrictions | filter `shop_is_purchasable` (bool) |
| `woocommerce_add_to_cart_validation` (`wc:includes/class-wc-ajax.php:570`) | min/max qty, restrictions | filter `shop_add_to_cart_validation` (object) |
| `woocommerce_add_cart_item_data` (`wc:includes/class-wc-cart.php:1337`) | product add-ons, personalisation | filter `shop_cart_item_data` (object) |
| `woocommerce_add_to_cart` (`…class-wc-cart.php:1490`), `woocommerce_cart_item_removed` (`:1519`) | tracking | actions `shop_cart_item_added`, `shop_cart_item_removed` |
| `woocommerce_before_calculate_totals` (`…class-wc-cart.php:1611`) | change line prices | pipeline `cart_totals` stage `items` |
| `woocommerce_cart_calculate_fees` (`…class-wc-cart.php:2294`) | surcharges | stage `fees` |
| `woocommerce_calculated_total` (`wc:includes/class-wc-cart-totals.php:909`) | final total | stage `total` |
| `woocommerce_coupon_is_valid` (`wc:includes/class-wc-discounts.php:1260`), `woocommerce_coupon_get_discount_amount` (`wc:includes/class-wc-coupon.php:527`) | custom coupon rules | filter `shop_coupon_is_valid`; stage `discounts` |
| `woocommerce_package_rates` (`wc:includes/class-wc-shipping.php:390`) | hide/alter rates | pipeline `shipping_rates` stage `filter` |
| `woocommerce_shipping_methods` (`:152`), `woocommerce_payment_gateways` (`wc:includes/class-wc-payment-gateways.php:92`), `woocommerce_available_payment_gateways` (`:388`) | register methods/gateways | filters `shop_shipping_methods`, `shop_payment_gateways`, `shop_available_gateways` |
| `woocommerce_checkout_fields` (`wc:includes/class-wc-checkout.php:321`), `woocommerce_checkout_process` (`:1427`) | field editors, validation | filter `shop_checkout_fields`, filter `shop_checkout_validate` |
| `woocommerce_checkout_create_order` (`:487`), `woocommerce_checkout_create_order_line_item` (`:611`), `woocommerce_checkout_order_processed` (`:1488`), `woocommerce_new_order` | save extra data, ERP sync | filter `shop_order_before_save`, action `shop_order_created` |
| `woocommerce_order_status_changed` (`wc:includes/class-wc-order.php:478`), `woocommerce_payment_complete` (`:186`), `woocommerce_order_refunded` (`wc:includes/wc-order-functions.php:752`) | fulfilment, CRM, accounting | actions `shop_order_status_changed`, `shop_payment_complete`, `shop_order_refunded` |
| `woocommerce_reduce_order_stock` (`wc:includes/wc-stock-functions.php:238`), `woocommerce_product_set_stock`, `woocommerce_low_stock`, `woocommerce_no_stock` (`:267-276`) | inventory sync | actions `shop_stock_changed`, `shop_low_stock`, `shop_out_of_stock` |
| `woocommerce_product_query` (`wc:includes/class-wc-query.php:650`), `woocommerce_get_catalog_ordering_args` (`:821`) | filters (HUSKY), custom sorting | core filter `query_spec`; filter `shop_orderby_options` |
| `woocommerce_email_classes` (`wc:includes/class-wc-emails.php:339`), `woocommerce_email_order_meta` | custom emails, extra email content | filter `shop_emails`, filter `shop_email_order_meta` (html) |
| `woocommerce_account_menu_items` (`wc:includes/wc-account-functions.php:138`) | account tabs | filter `shop_account_menu` |
| `woocommerce_product_data_tabs` / `_panels`, `woocommerce_process_product_meta`, `woocommerce_save_product_variation` (`wc:includes/admin/meta-boxes/…`) | extra product fields | other plugins declare `meta_fields` on `product` (shown in a tab, P6) |
| `woocommerce_order_actions` (`wc:includes/admin/meta-boxes/class-wc-meta-box-order-actions.php:227`) | custom admin actions | filter `shop_order_actions` + MCP |
| Template action hooks (`woocommerce_single_product_summary`, `woocommerce_before_shop_loop`, `woocommerce_after_shop_loop_item`, …) | inject markup | template hook points via `shop_template_slot` (html filter, sanitized) — SHOULD |

---

## 3. WP Rust mapping (MUST and SHOULD features)

### 3.1 Content types

| id | public | archive / slug | supports | taxonomies | notes |
|---|---|---|---|---|---|
| `product` | yes | `/shop/`, single `/product/<slug>/` | title, editor, excerpt (short description), thumbnail, revisions | `product_cat`, `product_tag`, `product_brand`, `product_shipping_class`, `pa_*` | `menu_icon: dashicons-archive`, position 26 |
| `product_variation` | no | — | title | `pa_*` (read only, for lookups) | `parent_id` = product; `menu_order` = position |
| `shop_order` | no | — | — | — | admin "Orders" (`dashicons-cart`), title generated "Order #N" |
| `shop_coupon` | no | — | title (= code, unique, case-insensitive) | — | admin under Marketing → Coupons (or under Orders) |

Order numbers are the post id (WC default). Refunds are table rows, not posts (WC `shop_order_refund`
posts are a storage detail).

### 3.2 Taxonomies

| id | hierarchical | object | slug | notes |
|---|---|---|---|---|
| `product_cat` | yes | product | `product-category` | term meta: `thumbnail_id` (int), `display_type` (string: default/products/subcategories/both), `order` (int) |
| `product_tag` | no | product | `product-tag` | |
| `product_brand` | yes | product | `brand` | SHOULD; term meta `thumbnail_id` |
| `product_shipping_class` | no | product, product_variation | — (not public) | SHOULD |
| `pa_<name>` (pattern, P4) | no | product, product_variation | `pa_<name>` or `<name>` when archives on | registry in table `shop_attributes`; term meta `order` (int) |

### 3.3 Typed meta

`product` (and `product_variation` where marked V):

| key | type | idx | V | notes |
|---|---|---|---|---|
| `product_type` | string | yes | | `simple` / `variable` / `grouped` / `external` |
| `price` | money | yes | V | regular price (core base stage reads it) |
| `sale_price` | money | | V | core base stage uses it when lower than `price` |
| `sale_from`, `sale_to` | datetime | | V | schedule (store timezone → UTC) |
| `active_price` | money | yes | V | price after schedule, base currency; for sorting and filters (WC `_price`) |
| `min_price`, `max_price` | money | yes | | variable/grouped range (WC `wc_product_meta_lookup.min_price/max_price`) |
| `on_sale` | bool | yes | | maintained with `active_price` |
| `sku` | string | yes | V | unique among products+variations (plugin check) |
| `gtin` | string | yes | V | SHOULD |
| `manage_stock` | bool | | V | variation may inherit parent ("parent" value → json? use `manage_stock` false + `stock_from_parent` bool) |
| `stock_from_parent` | bool | | V | WC variation `manage_stock = 'parent'` |
| `stock` | int | yes | V | P2 atomic |
| `stock_status` | string | yes | V | `instock` / `outofstock` / `onbackorder` |
| `backorders` | string | | V | `no` / `notify` / `yes` |
| `low_stock_amount` | int | | V | empty = store default |
| `sold_individually` | bool | | | |
| `weight`, `length`, `width`, `height` | decimal | yes | V | units from settings |
| `tax_status` | string | | | `taxable` / `shipping` / `none` |
| `tax_class` | string | | V | slug; `parent` for variations |
| `virtual`, `downloadable` | bool | | V | |
| `downloads` | json | | V | `[{id(uuid), name, media_id or url}]` |
| `download_limit`, `download_expiry` | int | | V | -1 = unlimited / never |
| `featured` | bool | yes | | |
| `catalog_visibility` | string | yes | | `visible` / `catalog` / `search` / `hidden` |
| `upsell_ids`, `cross_sell_ids`, `children` | json | | | int arrays; `children` for grouped |
| `product_url`, `button_text` | string | | | external |
| `purchase_note` | string | | | sanitized HTML |
| `attributes` | json | | | `[{taxonomy?:"pa_color", name?:"Material", values?:["a","b"], position, visible, variation}]`; global values are term ids in the taxonomy relation |
| `default_attributes` | json | | | `{"pa_color":"red"}` |
| `variation_attributes` | json | | V | `{"pa_color":"red","material":""}` ("" = any) |
| `variation_description` | string | | V | |
| `gallery` | json | | | media ids |
| `reviews_allowed` | bool | | | |
| `total_sales` | int | yes | | popularity sort |
| `average_rating` | decimal | yes | | rating sort |
| `review_count` | int | | | |
| `rating_counts` | json | | | `{"1":0,…,"5":n}` |

`shop_order`:

| key | type | idx | notes |
|---|---|---|---|
| `order_status` | string | yes | `pending processing on-hold completed cancelled refunded failed` (telegram-shop key kept) |
| `order_key` | string | yes | `bso_` + 24 random chars (≥ 128 bits); compare in constant time |
| `customer_id` | int | yes | 0 = guest |
| `currency` | string | | order currency (ISO 4217) |
| `base_currency`, `currency_rate` | string, decimal | | rate used for conversion at checkout (WOOCS keeps `_woocs_order_rate`, `live:` order meta) |
| `prices_include_tax` | bool | | snapshot of the setting |
| `order_total` | money | yes | telegram-shop key kept |
| `subtotal`, `discount_total`, `discount_tax`, `shipping_total`, `shipping_tax`, `cart_tax`, `total_tax`, `refunded_total` | money | | |
| `billing` | json | | `{first_name,last_name,company,address_1,address_2,city,state,postcode,country,email,phone}` |
| `shipping` | json | | same without email |
| `billing_email` | string | yes | search, guest verification, coupon per-email limits |
| `billing_name` | string | yes | search |
| `payment_method`, `payment_method_title`, `transaction_id` | string | `transaction_id` yes | |
| `customer_ip`, `customer_user_agent` | string | | personal data, retention policy |
| `created_via` | string | | `checkout` / `admin` / `mcp` / `telegram` |
| `customer_note` | string | | |
| `date_paid`, `date_completed` | datetime | yes | |
| `cart_hash` | string | | reuse of a pending order with the same cart (WC `order_awaiting_payment`) |
| `stock_reduced`, `download_permissions_granted`, `new_order_email_sent`, `recorded_sales`, `recorded_coupon_usage` | bool | | idempotency flags (WC same names) |

`shop_coupon`: `discount_type` (string), `amount` (decimal for percent; money for fixed — store
`amount` decimal + `amount_money` money; simpler: `amount` decimal, currency = base), `date_expires`
(datetime, idx), `individual_use` (bool), `product_ids`, `excluded_product_ids`,
`product_categories`, `excluded_product_categories` (json int arrays), `exclude_sale_items` (bool),
`minimum_amount`, `maximum_amount` (money), `email_restrictions` (json strings, lower-case, `*`
wildcards as WC), `usage_limit`, `usage_limit_per_user`, `limit_usage_to_x_items` (int),
`usage_count` (int, idx), `free_shipping` (bool).

User meta (`customer`): `billing` (json), `shipping` (json), `paying_customer` (bool), `last_order_id`
(int), `vat_exempt` (bool, SHOULD).

### 3.4 Tables (declared, with retention where data accumulates)

| table | columns (type) | keys | retention |
|---|---|---|---|
| `shop_attributes` | id (id), name (varchar 28, `pa_` + ≤ 28 = 32 like WC `wc:includes/wc-attribute-functions.php:152-160`), label (varchar 200), type (varchar 20: select), orderby (varchar 20: menu_order/name/name_num/id), public (bool) | PK id, unique name | — |
| `shop_order_items` | id (id), order_id (bigint), item_type (varchar 20: line_item/shipping/fee/coupon/tax), name (text), product_id, variation_id (bigint), quantity (int), tax_class (varchar 64), subtotal, subtotal_tax, total, total_tax (decimal), taxes (json: rate id → amount), method_id (varchar 64; shipping/coupon code), meta (json: attributes chosen, purchase note, coupon data) | PK id, idx order_id, idx product_id | follows the order |
| `shop_order_notes` | id, order_id, note (text), to_customer (bool), added_by (varchar 60: user/system), created_at (datetime) | idx order_id | follows the order |
| `shop_refunds` | id, order_id, amount (decimal), reason (text), refunded_by (bigint), lines (json: item id → qty, total, tax), restocked (bool), via_gateway (bool), created_at | idx order_id | follows the order |
| `shop_sessions` | session_key (char 43, random, base64url 256 bits), user_id (bigint null), data (json), expires_at (datetime), updated_at (datetime) | PK session_key, idx expires_at, idx user_id | expired rows removed by cron + `retention: 14d` safety |
| `shop_reserved_stock` | order_id, product_id (bigint), quantity (int), expires_at (datetime) | PK (order_id, product_id), idx (product_id, expires_at) | expired rows removed by cron |
| `shop_coupon_holds` | coupon_id, order_id (bigint), email (varchar 200), expires_at | PK (coupon_id, order_id) | expired removed |
| `shop_coupon_usage` | coupon_id, order_id, user_id, email, used_at | idx (coupon_id, email), idx (coupon_id, user_id) | kept (counters) |
| `shop_tax_rates` | id, country (char 2), state (varchar 200), postcodes (json), cities (json), rate (decimal 4 dp), name (varchar 200), priority (int), compound (bool), shipping (bool), sort (int), tax_class (varchar 200) | idx country, idx tax_class | — |
| `shop_tax_classes` | slug (varchar 200), name | PK slug | — |
| `shop_shipping_zones` | id, name, sort (int), regions (json: `[{type: country/state/continent/postcode, code}]`) | PK id | — |
| `shop_shipping_methods` | instance_id (id), zone_id, method_id (varchar 64), sort (int), enabled (bool), settings (json, typed per method) | idx zone_id | — |
| `shop_download_permissions` | id, download_id (char 36), product_id, order_id, user_id (null), email, token (char 43), downloads_remaining (int null), granted_at, expires_at (null), download_count (int) | idx (order_id), unique token | follows the order |
| `shop_download_log` | id, permission_id, user_id, ip, at | idx permission_id | `retention: 365d` |
| `shop_reviews` (if no P8) | id, product_id, user_id, author_name, author_email, rating (int 1-5), content (text), verified (bool), status (varchar 20: pending/approved/spam/trash), created_at, ip | idx (product_id, status) | spam/trash `30d` |
| `shop_attribute_lookup` (SHOULD) | product_id, variation_id, taxonomy (varchar 32), term_id, in_stock (bool) | idx (taxonomy, term_id, in_stock) | rebuilt on save — WC `wc:src/Internal/ProductAttributesLookup` |

### 3.5 Settings (groups, keys, types)

All `group.key`, one settings page "Shop settings" with tabs = sections (WC tabs).

| group | keys (type) |
|---|---|
| `shop_general` | `store_address`, `store_address_2`, `store_city`, `store_postcode` (string), `store_country` (string `GB` / `GB:LND`), `selling_locations` (string all/all_except/specific), `selling_countries_except`, `selling_countries` (json), `ship_to` (string: all/specific/disabled — WC `ship_to_countries`), `ship_to_countries` (json), `default_customer_address` (string base/none/geolocation), `enable_coupons` (bool), `calc_discounts_sequentially` (bool). Currency, symbol position, separators and decimals are **core currency settings** (constitution 7.9), not shop settings. |
| `shop_products` | `shop_page_id`, `cart_page_id`, `checkout_page_id`, `myaccount_page_id`, `terms_page_id` (int), `per_page` (int, 12), `columns` (int, 3), `default_orderby` (string), `cart_redirect_after_add` (bool), `ajax_add_to_cart` (bool), `placeholder_image` (int), `weight_unit` (string kg/g/lbs/oz), `dimension_unit` (string m/cm/mm/in/yd), `enable_reviews`, `review_verified_label`, `review_verified_required`, `review_rating_enabled`, `review_rating_required` (bool), `manage_stock` (bool), `hold_stock_minutes` (int), `notify_low_stock`, `notify_no_stock`, `notify_backorder` (bool), `stock_email_recipient` (string email), `low_stock_amount` (int 2), `no_stock_amount` (int 0), `hide_out_of_stock` (bool), `stock_format` (string ""/low_amount/no_amount), `download_method` (string force/redirect), `downloads_require_login`, `downloads_grant_after_payment` (bool) |
| `shop_tax` | `enabled` (bool), `prices_include_tax` (bool), `based_on` (string shipping/billing/base), `shipping_tax_class` (string inherit/slug), `round_at_subtotal` (bool), `display_shop`, `display_cart` (string incl/excl), `price_suffix` (string, placeholders `{price_including_tax}` `{price_excluding_tax}`), `total_display` (string single/itemized) |
| `shop_shipping` | `enabled` (bool), `calculator_on_cart` (bool), `cost_requires_address` (bool), `hide_rates_when_free` (bool), `destination` (string shipping/billing/billing_only) |
| `shop_accounts` | `guest_checkout`, `checkout_login_reminder`, `signup_at_checkout`, `signup_on_myaccount`, `generate_username`, `generate_password` (bool), `registration_privacy_text`, `checkout_privacy_text` (string), `erase_orders_on_request`, `erase_downloads_on_request` (bool), `retain_inactive_accounts`, `retain_pending_orders`, `retain_failed_orders`, `retain_cancelled_orders`, `retain_completed_orders` (string `"6 months"` style → parse to days) |
| `shop_emails` | `from_name`, `from_address`, `header_image` (int), `footer_text` (string), `base_color`, `background_color`, `body_background_color`, `text_color` (string hex) + per email `<email_id>_enabled` (bool), `<email_id>_recipient`, `_subject`, `_heading`, `_additional_content` (string), `_format` (string html/plain) |
| `shop_endpoints` | `order_pay`, `order_received`, `orders`, `view_order`, `downloads`, `edit_account`, `edit_address`, `lost_password`, `logout` (string slugs) |
| `shop_gateway_bacs` | `enabled` (bool), `title`, `description`, `instructions` (string), `accounts` (json `[{account_name, account_number, bank_name, sort_code, iban, bic}]`) |
| `shop_gateway_cheque` | `enabled`, `title`, `description`, `instructions` |
| `shop_gateway_cod` | `enabled`, `title`, `description`, `instructions`, `enable_for_methods` (json shipping method ids), `enable_for_virtual` (bool) |

### 3.6 Pipelines and stages

**Core `price` pipeline** (`base → rules → currency_conversion → rounding → tax → display`,
`core/src/pipelines.rs`). The shop plugin plugs in:

- `price.base` (after the core handler): for a variation, read its own `price`/`sale_price`; apply the sale
  schedule (`sale_from`/`sale_to` vs now — WC `is_on_sale()` checks dates at runtime too); for
  variable/grouped with `product_id` of the parent return `min_price` and put `max_price` into
  `notes.range` for "from–to" display.
- `price.tax`: when `shop_tax.enabled` and the stored price type (incl/excl) differs from the display
  mode, convert using the **shop base location** rates for the product's tax class (WC
  `wc_get_price_to_display`, `wc:includes/wc-product-functions.php:1703`; prices of customers outside the base location are
  adjusted by default, filter `woocommerce_adjust_non_base_location_prices`, `wc:includes/class-wc-cart-totals.php:449`). Put `notes.tax_suffix` for the display stage.
- Does not touch `currency_conversion` (core).

**New pipeline `cart_totals`** (declared by `shop`, payload `object` = CartContext, §4.4):
`items → discounts → fees → shipping → tax → rounding → total`.
- `items`: line unit prices from `price` pipeline (stopped after `rounding`, target currency = session
  currency), quantity, line subtotal; other plugins may change unit price here (WC
  `woocommerce_before_calculate_totals`).
- `discounts`: coupons in applied order (sequential or not), per-line discount amounts.
- `fees`: fees added by plugins (name, amount, taxable, tax class).
- `shipping`: chosen rates from the `shipping_rates` pipeline per package.
- `tax`: taxes per line, shipping, fees (exempt customers skip).
- `rounding`: rounding rules §4.5.
- `total`: grand total = sum of rounded parts; clamp at ≥ 0 (WC `max(0, …)`, `wc:includes/class-wc-cart-totals.php:909`).

**New pipeline `shipping_rates`** (payload object = package: destination, lines, contents cost,
applied coupons): `zone_match → methods → filter`. `zone_match` finds the first zone by sort order
whose regions match (postcode wildcards/ranges, state, country, continent; zone 0 otherwise);
`methods` asks each enabled method instance for rates (core methods flat_rate, free_shipping,
local_pickup; others via filter `shop_shipping_methods`); `filter` = WC `woocommerce_package_rates`
(hide others when free, etc.).

### 3.7 Hooks the plugin defines (`hooks.defines`)

| name | kind | payload | fired |
|---|---|---|---|
| `shop_is_purchasable` | filter | bool (args product id) | catalog + add to cart |
| `shop_add_to_cart_validation` | filter | object `{ok, error, product_id, variation_id, quantity}` | before add |
| `shop_cart_item_data` | filter | object | building a line |
| `shop_cart_item_added`, `shop_cart_item_removed` | action | object | after |
| `shop_coupon_is_valid` | filter | object `{ok, error, coupon_id, cart}` | apply + checkout |
| `shop_checkout_fields` | filter | json | building checkout form and its input schema |
| `shop_checkout_validate` | filter | object `{errors: [...], data}` | place order |
| `shop_order_before_save` | filter | object (order draft) | before commit |
| `shop_order_created` | action | post | after commit |
| `shop_order_status_changed` | action | object `{order_id, from, to, note}` | every transition |
| `shop_payment_complete` | action | object `{order_id, transaction_id}` | |
| `shop_order_refunded` | action | object `{order_id, refund_id, amount}` | |
| `shop_stock_changed` | action | object `{product_id, from, to, order_id}` | |
| `shop_low_stock`, `shop_out_of_stock`, `shop_backorder` | action | post / object | thresholds |
| `shop_payment_gateways` | filter | json `[{id,title,description,supports:[refunds]}]` | gateway registry |
| `shop_available_gateways` | filter | json | checkout |
| `shop_process_payment` | filter | object `{gateway, order_id, result, redirect}` | gateway plugins answer for their id |
| `shop_process_refund` | filter | object `{gateway, order_id, amount, reason, ok, error}` | |
| `shop_shipping_methods` | filter | json | method registry |
| `shop_orderby_options` | filter | json | sorting select |
| `shop_account_menu` | filter | json | account tabs |
| `shop_order_actions` | filter | json | admin actions list |
| `shop_emails` | filter | json | email registry |
| `shop_email_order_meta` | filter | html | email body extension |
| `shop_template_slot` | filter | html (args slot name, product id) | SHOULD: template hook points |

The plugin also **uses** core hooks `post_saved` (recompute `active_price`, `min/max_price`,
`on_sale`, lookups, SKU uniqueness), `post_deleted`, `user_registered`, `query_spec` (catalog
visibility, hide out of stock, orderby).

### 3.8 Routes (front and actions)

All routes mutate only with CSRF (P1 for guests); all inputs schema-validated; prices never accepted.

| id | method | path | capability | rate | input |
|---|---|---|---|---|---|
| `cart_add` | POST | `/shop/cart/add` | public | 30/min | product_id, variation_id, quantity, attributes (object of strings), extra (declared by filters) |
| `cart_add_link` | GET | `/?add-to-cart=<id>` compat → handled as `/shop/cart/add-link/{id}` | public | 10/min | id, quantity — SHOULD; only adds, then redirects (WC accepts GET without nonce, `wc:includes/class-wc-form-handler.php:1021-1039`) |
| `cart_update` | POST | `/shop/cart/update` | public | 60/min | lines `{key: qty}` |
| `cart_remove` / `cart_undo` | POST | `/shop/cart/remove`, `/shop/cart/undo` | public | 60/min | key |
| `cart_coupon_apply` / `_remove` | POST | `/shop/cart/coupon` (DELETE for remove) | public | **10/min per visitor and IP** | code |
| `cart_shipping` | POST | `/shop/cart/shipping` | public | 60/min | package index, rate id; or calculator destination |
| `cart_fragment` | GET | `/shop/cart/fragment` | public | 120/min | — (mini-cart HTML + count; `Cache-Control: no-store`) |
| `checkout_review` | POST | `/shop/checkout/review` | public | 60/min | address fields → returns totals, rates, gateways |
| `checkout_place` | POST | `/shop/checkout` | public | 5/min | fields from `shop_checkout_fields`, payment_method, shipping choice, terms, create_account, password |
| `order_pay` | POST | `/shop/order-pay/{id}` | public (key) | 5/min | key, payment_method |
| `order_verify_email` | POST | `/shop/order/verify-email` | public | 5/min | order id, key, email |
| `order_cancel` | POST | `/shop/order/cancel` | public (key or owner) | 5/min | id, key (only pending/failed) |
| `account_address` | POST | `/my-account/edit-address/{billing|shipping}` | `read` | 20/min | address fields |
| `account_details` | POST | `/my-account/edit-account` | `read` | 10/min | names, display name, email, password change (needs current) |
| `download` | GET | `/shop/download/{token}` | public (token) | 30/min | token (+ login if setting) |
| `review_submit` | POST | `/shop/review` | public or `read` per setting | 3/min | product_id, rating, content, name, email |
| `order_tracking` | POST | `/shop/order-tracking` | public | 5/min | order id, billing email — SHOULD |

Page URLs (`/shop/`, `/product/<slug>/`, `/product-category/…`, `/cart/`, `/checkout/`,
`/checkout/order-received/{id}/?key=`, `/my-account/…`) are content routes rendered by the theme; the
cart/checkout/account pages are core pages with slugs from `shop_products.*_page_id` containing the
shortcodes `[shop_cart]`, `[shop_checkout]`, `[shop_my_account]` (WC does the same, `live:` pages 5, 6, 7
contain `woocommerce_cart` / `woocommerce_checkout` / `woocommerce_my_account`). Endpoint sub-paths
(`order-received`, `view-order/{id}`, `edit-address/…`) are routes of the plugin that render the page
with the endpoint set (P5).

### 3.9 MCP tools

| tool | scope | readonly | notes |
|---|---|---|---|
| `catalog.search`, `catalog.filter`, `catalog.product` | public | yes | moved from telegram-shop; outputs: id, title, url, price display, regular, sale, on_sale, stock_status (no quantities), image, categories, attributes, rating; `maxItems` 50 |
| `catalog.categories`, `catalog.attributes` | public | yes | term lists with counts |
| `cart.quote` | public | yes | lines in → totals out (no session, no personal data) — SHOULD |
| `products.list`, `products.get` | executor | yes | full product incl. stock, cost |
| `products.save`, `products.delete`, `variations.save`, `variations.generate` (all combinations), `stock.set` | admin | no | |
| `attributes.save`, `attributes.terms_save` | admin | no | |
| `orders.list`, `orders.get` | executor (profile `support-bot`) | yes | personal data → executor/admin only |
| `orders.set_status`, `orders.add_note`, `orders.refund`, `orders.resend_email`, `orders.create` | admin | no | refund requires `amount` ≤ remaining |
| `coupons.list`, `coupons.save`, `coupons.delete` | admin | no | |
| `customers.list`, `customers.get` | admin | yes | |
| `shipping.zones`, `shipping.save_zone`, `tax.rates`, `tax.save_rates` | admin | no/yes | |
| `reports.sales` | admin | yes | period, totals, orders count, top products |
| `shop.import_wc` | admin | no | import from a WooCommerce export (CSV / WC REST JSON dump) — used by `wprust-implement` |

### 3.10 Admin screens (wp-admin style)

- **Products** (`edit?post_type=product`): list with columns thumbnail, name, SKU, stock, price, categories,
  tags, featured, date (P7); filters by category, product type, stock status; bulk edit price/stock/
  status; quick edit. Submenu: All Products, Add New, Categories, Tags, Attributes, Brands (SHOULD),
  Shipping classes (SHOULD), Reviews.
- **Product edit**: classic editor (description), "Product short description" box (excerpt), "Product
  data" box (P6) with type select + Virtual/Downloadable and tabs General (prices, schedule, tax,
  external URL/button, downloads), Inventory (SKU, GTIN, manage stock, qty, backorders, low stock,
  sold individually, stock status), Shipping (weight, dims, class), Linked Products (upsells,
  cross-sells, grouped children with product search), Attributes (add global/local, values, visible,
  for variations), Variations (generate, bulk actions, per-variation fields), Advanced (purchase note,
  menu order, reviews). Product image + gallery boxes. Until P6: the typed Fields box.
- **Attributes** (`admin_pages`, parent products): left form add attribute (name, slug, archives,
  sort order), right table; "Configure terms" → term screen of `pa_*`.
- **Orders**: status views with counts (`live:` "On hold (3)", "Cancelled (3)"), search (id, name,
  email, SKU), filters by date and customer, bulk mark processing/on-hold/completed/cancelled, trash,
  preview modal. Order edit: General (date, status, customer), Billing, Shipping (editable), Items
  (lines, add product/fee/shipping/tax, recalculate, refund panel with per-line qty/amount/restock),
  Notes box (private / to customer), Order actions (resend order details to customer, to admin,
  regenerate download permissions — `live:` select `wc_order_action`), Downloads box.
- **Coupons**: list (code, type, amount, description, product ids, usage/limit, expiry), edit with tabs
  General / Usage restriction / Usage limits, "Generate coupon code".
- **Customers**: list (name, email, orders, total spent, last order, location) — SHOULD.
- **Settings** (one page, tabs): General, Products (General / Inventory / Downloadable), Tax (options,
  Standard / Reduced / Zero rate tables with CSV import), Shipping (Zones, Options, Classes), Payments
  (BACS / Cheque / COD settings), Accounts & Privacy, Emails (list + per email settings + template
  preview), Advanced (page setup, endpoints).
- **Reports** (SHOULD): Orders by date (gross, net, orders, items, refunds, coupons, shipping), top
  sellers, stock (low / out / most stocked). Dashboard widget "Shop status" (sales this month, orders
  awaiting processing, low/out of stock counts).

### 3.11 Theme templates and template functions

Templates the theme provides (plugin ships defaults, P5): `archive-product` (shop and product
taxonomies), `single-product`, `shop/content-product` (loop item), `shop/cart`, `shop/cart-empty`,
`shop/mini-cart`, `shop/checkout/form`, `shop/checkout/thankyou`, `shop/checkout/order-pay`,
`shop/myaccount/{navigation,dashboard,orders,view-order,form-edit-address,form-edit-account,downloads,form-login}`,
`shop/emails/*` (HTML + plain), `shop/notices`, `shop/single/{gallery,price,add-to-cart-simple,add-to-cart-variable,add-to-cart-grouped,add-to-cart-external,tabs,attributes,reviews,related,upsells}`.

Template functions (role `template_functions`):

| function | returns |
|---|---|
| `product(id)` | product view model: type, prices (Money + display), on_sale, stock (status + text), sku, dims, weight, attributes (visible), gallery, ratings, purchasable, add_to_cart (url, text, ajax) |
| `variations(id)` | variation matrix for the variable form (attributes → price, stock, image, sku); no stock numbers unless `stock_format` shows them |
| `price_html(id)` | formatted price with sale strike-through, ranges, tax suffix |
| `shop_query(args)` | the main loop with sorting, paging, visibility rules (wraps core `query`) |
| `shop_orderby()` | sorting options + current |
| `result_count()` | "Showing a–b of n results" |
| `related(id, n)`, `upsells(id)`, `cross_sells()` | product lists |
| `rating_html(id)`, `reviews(id, page)` | |
| `cart()` | lines (key, product, qty, unit price, line total, remove nonce), counts |
| `cart_totals()` | subtotal, discounts per coupon, fees, shipping packages + rates + chosen, taxes (itemized or single), total |
| `checkout_fields()` | grouped fields with values, required, labels, country/state lists |
| `payment_methods()` | available gateways with descriptions |
| `shop_notices()` | flash notices (success / error / info), consumed once |
| `customer_orders(page)` | current user's orders (own only) |
| `order_view(id, key?)` | order details if allowed (§5) |
| `account_menu()` | endpoints + labels |
| `shop_url(name)` | cart / checkout / shop / account / endpoint URLs |

Shortcodes (role `shortcode`): `shop_cart`, `shop_checkout`, `shop_my_account`, `products` (attrs:
limit, columns, orderby, order, category, tag, ids, skus, on_sale, best_selling, top_rated, visibility,
paginate), `add_to_cart` (id, show_price, quantity), `product_page` (id) — SHOULD — and aliases with
the WooCommerce names (`woocommerce_cart`, `woocommerce_checkout`, `woocommerce_my_account`) so imported
pages keep working.

---

## 4. Data model, state machines, sessions, rounding

### 4.1 Entities

```
Product (post: product)            ─┬─< Variation (post: product_variation, parent_id)
  meta (§3.3), terms (cat, tag,     │
  brand, pa_*), children (grouped)  └─< Review (shop_reviews or comments)
Attribute (shop_attributes) ──< Term (taxonomy pa_<name>)
Order (post: shop_order) ──< OrderItem (shop_order_items: line/shipping/fee/coupon/tax)
                         ──< OrderNote (shop_order_notes)
                         ──< Refund (shop_refunds)
                         ──< DownloadPermission (shop_download_permissions) ──< DownloadLog
                         ──< ReservedStock (shop_reserved_stock, while pending)
Coupon (post: shop_coupon) ──< CouponUsage, CouponHold
Customer (core user, role customer, meta billing/shipping)
Session (shop_sessions: visitor or user cart)
ShippingZone ──< ShippingMethodInstance ; TaxClass ──< TaxRate
```

### 4.2 Product rules

- `product_type` decides which fields are used: external ignores stock/shipping and has no cart (the
  button is a link to `product_url`, `live:` `<form class="cart" action="https://www.amazon.com/…">`);
  grouped has no own price (range of children); variable has no own price, stock may be managed at
  parent level (variations with `stock_from_parent`).
- **Purchasable** = published (or private for admins), has a price (zero allowed), not external, and
  for variations: parent published and all variation attributes chosen (an "any" attribute must be
  provided by the buyer, and must be a valid term/value of the parent).
- **Stock status** is derived when `manage_stock`: `stock > no_stock_amount` → instock; else
  `backorders != no` → onbackorder; else outofstock. Variable parent status = instock if any variation
  is instock.
- `active_price` / `min_price` / `max_price` / `on_sale` are recomputed on save and by the cron job
  `scheduled_sales` (daily at 00:05 store time, like WC's daily `woocommerce_scheduled_sales`) and at
  the exact schedule boundary when the next boundary is known (store the next boundary as a one-shot
  job).

### 4.3 Order status machine

WooCommerce does not restrict transitions (any status can be set from the admin; the side effects are
attached to statuses through hooks, §2.5). WP Rust keeps that freedom for administrators but makes
the side effects **idempotent and flag-driven**, exactly as WC does with `order_stock_reduced`,
`recorded_sales`, `recorded_coupon_usage_counts`.

```
             place order (gateway decides)
  (new) ──► pending ──payment_complete──► processing ──ship──► completed
               │  │                         │  ▲                 │
               │  └──BACS/cheque/COD*──► on-hold ─paid─┘          │
               │                            │                    │
               ├──timeout (hold_stock)──► cancelled ◄────────────┤ (admin)
               ├──gateway error───────► failed ──retry pay──► pending/processing
               └──────────────────────────────────────────► refunded (full refund, from any paid status)
  * COD → processing (or on-hold when the order has a downloadable item) — wc:includes/gateways/cod/class-wc-gateway-cod.php:137
```

Side effects by entering a status (when the flag is not yet set / is set):

| enter | stock | sales counters | coupon usage | downloads | reserved stock | emails |
|---|---|---|---|---|---|---|
| pending | restore if reduced | — | count (WC counts on pending too, `wc:includes/wc-order-functions.php:1093`) | — | reserve at checkout | — |
| on-hold | reduce once | record once | count | — | release | admin New order (from pending/failed/cancelled), customer On-hold |
| processing | reduce once | record once | count | grant | release | admin New order (from pending/failed/cancelled), customer Processing |
| completed | reduce once | record once | count | grant | release | customer Completed; `date_completed` |
| cancelled | restore if reduced | un-record when from completed/processing/on-hold | uncount | — | release | admin Cancelled (from processing/on-hold/pending), customer Cancelled (from processing/on-hold) |
| failed | restore if reduced | — | uncount | — | release | admin Failed (from pending/on-hold), customer Failed |
| refunded | (restock per refund line) | — | — | revoke for refunded lines (`wc:includes/wc-order-functions.php:615-635`) | — | customer Refunded |

Payment completion: `payment_complete(transaction_id)` sets `date_paid`, `transaction_id`, status
`processing`, or `completed` when no line needs processing (all lines virtual + downloadable, WC
`needs_processing`). Unpaid `pending` orders created via checkout are cancelled after
`hold_stock_minutes` (cron every 5 minutes, WC reschedules a single action every hold period,
`wc:includes/wc-order-functions.php:1104-1172`). Refund: amount ≤ total − refunded; a refund equal to
the remaining total moves the order to `refunded` (WC `wc_order_fully_refunded`).

### 4.4 Cart session design

- Cookie `bs_visitor` (core, P1): random 256-bit id, HttpOnly, Secure on HTTPS, SameSite=Lax,
  lifetime = session expiry. The cookie is **set only on the first cart write**, never on catalog
  views (keeps pages cacheable — WC also sets its cookie lazily, on cart writes or the order-pay page,
  `wc:includes/class-wc-session-handler.php:91-92,304-307`). Pages with a cart cookie bypass
  `page-cache` for the mini-cart fragment only (`/shop/cart/fragment`, `no-store`).
- Row in `shop_sessions` keyed by the cookie id (guest) or bound to `user_id` after login. Data JSON:
  `{currency, lines: {key: {product_id, variation_id, attributes, quantity, data}}, coupons: [codes],
  chosen_shipping: {package: rate_id}, customer: {billing, shipping (country/state/postcode/city only
  until checkout)}, removed: {key: line}, awaiting_order_id, notices: []}`.
- **Totals are never stored as truth**: computed by `cart_totals` on every view and again at checkout
  (WC stores `cart_totals` in session only as a cache).
- Expiry: guests 48 h, users 7 days, renewed when less than 1 day remains (WC defaults,
  `wc:includes/class-wc-session-handler.php:391-441`); cron `cleanup_sessions` every 12 h deletes
  expired rows (WC `woocommerce_cleanup_sessions`, `wc:includes/class-woocommerce.php:1790`).
- Login merges the guest cart into the user's cart (same line keys add quantities, respecting stock
  and sold individually) and deletes the guest row; logout keeps the user row.
- Line key = SHA-256 of `product_id|variation_id|sorted attributes|canonical extra data` (WC md5,
  `wc:includes/class-wc-cart.php:1151-1178`).
- Concurrency: last write wins per session (single visitor); every write re-validates lines (product
  still purchasable, stock available minus reserved).

### 4.5 Money, tax and rounding rules

WooCommerce keeps unrounded values while calculating and rounds totals (rounding guide in
`wc:includes/class-wc-cart-totals.php:8-10`), uses a precision of max(decimals+2, 6)
(`wc:includes/wc-core-functions.php:1899-1903`, `WC_ROUNDING_PRECISION = 6`), rounds discounts half-down
and tax half-up (half-down when prices include tax) (`wc:includes/class-woocommerce.php:557-559`).
WP Rust rules:

1. All amounts are `Money` (Decimal). No floats anywhere, including tax rates (`decimal`, 4 dp).
2. Product prices are entered in the **base currency** (core), converted by the core `price` pipeline
   to the session currency; the cart is calculated in the session currency from the converted and
   **rounded** unit prices (`rounding` stage), so what the buyer sees per unit is what he pays.
3. Fixed amounts in settings (coupon fixed amounts, min/max spend, free shipping min amount, flat rate
   costs) are base-currency values converted through `price` (`product_id: 0`) at use time.
4. Line subtotal = unit × qty (exact). Percent coupon per line = subtotal × pct, rounded to currency
   decimals **half-down** per line; fixed-cart coupons are split proportionally to line subtotals and
   the remainder cents are given one by one to lines in order (WC `apply_coupon_remainder`); fixed
   product = amount × qty capped at the line price.
5. Tax per line = line total × rate (exclusive) or line total − line total / (1 + rate) (inclusive), compound
   rates applied after non-compound in priority order (`wc:includes/class-wc-tax.php:128-160`).
   Rounded per line to currency decimals (half-up exclusive / half-down inclusive) unless
   `round_at_subtotal`, then rounded once per rate on the sum.
6. Shipping and fee taxes are rounded separately (WC same, `wc:includes/class-wc-cart-totals.php:896-901`).
7. Grand total = Σ rounded line totals + Σ rounded fees + Σ rounded shipping + Σ rounded taxes; the
   order stores exactly these parts, so `order_total` always equals the sum of its items (refunds and
   reports can be recomputed).
8. The order stores currency, base currency and the rate used; changing rates later never changes an
   order.
9. Comparisons (min spend, free shipping threshold) are made in the same currency after conversion; the
   type system forbids cross-currency comparison (law 5).

---

## 5. Security notes specific to shops

1. **Price never from the client.** Routes accept product id, variation id, attributes and quantity only;
   unit price, totals, discounts, shipping cost and tax are computed on the server at every view and
   recomputed inside `checkout_place`; the order is created from the recomputed cart, not from the
   review the buyer saw (`plugins/my-orders` 0.1.0 is the negative example, CWE-602).
2. **Quantities**: integer, 1 ≤ qty ≤ 9999 (input schema), sold-individually forces 1; reject negative
   and zero (zero = remove).
3. **Stock races**: reserve at order creation in `shop_reserved_stock` using P2/P3 (available = stock −
   active reservations of other orders, checked in the same statement — WC does
   `SELECT … FOR UPDATE`, `wc:src/Checkout/Helpers/ReserveStock.php:254-256`); reduce with an atomic
   decrement that fails below zero unless backorders are allowed; the per-order `stock_reduced` flag
   prevents double reduction when a gateway callback and the admin both change the status.
4. **Coupon abuse**: per-visitor+IP rate limit on apply; usage limits checked again at checkout and
   enforced with holds (`shop_coupon_holds`, expiring with the reservation, WC `check_and_hold_coupon`);
   per-user limits match by user id **and** by billing email (lower-cased) so guests cannot bypass;
   `individual_use` and `exclude_sale_items` validated server-side; codes compared case-insensitively;
   no oracle difference between "unknown" and "expired" beyond the WC user messages.
5. **IDOR on orders and account**: `view-order/{id}`, downloads and addresses only for
   `order.customer_id == current user` (answer exactly like "not found" otherwise); MCP `orders.*` only
   for executor/admin keys; public MCP tools and `catalog.*` never output stock quantities, customer or
   order data (closed output schemas, law 12).
6. **Guest order access by key**: order-received / order-pay require `id` + `order_key`
   (constant-time compare); after 10 minutes from creation, or when the visitor is not the session
   that placed the order, also require the billing email (WC
   `wc:src/Internal/Utilities/Users.php:81-120`); keys are ≥ 128 bits; the key never appears in logs.
   Download links carry their own random token per permission, not the order key + email as WC.
7. **CSRF**: every mutating route requires the core nonce, also for guests (P1) — WC uses nonces on
   cart update/remove (`woocommerce-cart`), checkout (`woocommerce-process_checkout`), coupons
   (`apply-coupon`), account forms; it accepts `?add-to-cart=` without a nonce (low impact, only adds).
8. **Payment callbacks** (gateway plugins): verify signatures, amounts and currency against the stored
   order, idempotent by transaction id; never trust return URLs to mark orders paid.
9. **Checkout abuse**: rate limit per IP and visitor; account creation at checkout follows the same
   password rules and email uniqueness as core registration; no account enumeration through "email
   already registered" (generic message + login link).
10. **Personal data**: billing/shipping, IP and user agent are personal data → never in public outputs,
    retention settings (`shop_accounts.retain_*`) enforced by the cleaner; GDPR export/erase SHOULD.
11. **Output**: product content, purchase notes, review text are sanitized HTML / escaped text; customer
    names in admin and emails are escaped (telegram-shop lesson with names containing markup).
12. **Downloads**: files served only from media or an allowlist of directories (WC
    `enforce_approved_download_dirs`, `wc_product_download_directories`); no remote URL fetch on behalf
    of the buyer (redirect only).
13. **Admin actions**: refunds and status changes need `edit_shop_orders` (new capability), logged in
    order notes with the acting user/key.
14. Analyzer findings to keep in mind (WC itself, not ported code): `ajax_nopriv` in
    `wc:src/Internal/OrderReviews/SubmissionHandler.php:58`, public REST in
    `wc:src/Admin/API/MobileAppQRLogin.php:220,298,377` — not relevant to the port (features SKIP),
    listed in the summary JSON.

New capabilities (`capabilities` in plugin.json, given to administrator and a new role `shop_manager`):
`manage_shop`, `edit_products`, `edit_shop_orders`, `edit_shop_coupons`, `view_shop_reports`. Role
`customer` = `read`.

---

## 6. Build plan

Every stage: plan in `tasks/`, tests in `plugins/shop/tests/` (full scenarios through
`build_runtime` + `Host::mock`), `wprust build` green, tag `shop-stage-N`, PLUGIN.md updated,
parity screenshots against the live site for front screens.

### Stage 1 — Catalog (enough to transfer demo.products-filter.com)

Core: P4 (`pa_*` pattern), P5 (plugin templates). Plugin: content types `product`
(+ `product_variation` declared, unused), taxonomies `product_cat`, `product_tag`, `pa_*`; meta for
simple + external (§3.3 without downloads); `shop_attributes` table + Attributes screen; settings
`shop_products` (catalog part), `shop_general`; `price.base` stage (sale schedule, active_price);
cron `scheduled_sales`; templates archive/single/loop; template functions `product`, `price_html`,
`shop_query`, `shop_orderby`, `result_count`, `related`, `upsells`; shortcode `products`; public MCP
`catalog.*`; admin MCP `products.save`, `attributes.save`, `shop.import_wc`; typed Fields box for
editing. telegram-shop switched to `requires: ["shop"]`.

Acceptance:
- Import of the 48 demo products, 22 categories, 8 tags, 5 attributes with terms, images and SKUs:
  counts equal, every product reachable at the same URL `/product/<slug>/`, categories at
  `/product-category/<path>/`.
- `/shop/` shows 12 per page in 3 columns, 4 pages, "Showing 1–12 of 48 results"; each sorting option
  orders correctly (price uses `active_price`, numeric not string).
- Sale: a product with `sale_price` < `price` shows struck regular + sale price; with `sale_to` in the
  past it shows the regular price without running the cron; cron updates `active_price`.
- External product: "Buy product" button goes to `product_url` (GET form like WC), no cart.
- Single product: gallery, short description, SKU, categories, tags, "Additional information" table
  with visible attributes + weight (kg) + dimensions (cm), related (shared cat/tag), upsells.
- Price display through the core pipeline in UAH (second currency) uses the core rate and rounding.
- Public MCP outputs contain no stock quantities and pass the closed-schema build check.

### Stage 2 — Reviews, ratings, visibility, search, facets

P8 or `shop_reviews`; star ratings in loop and product page; rating-required and verified-only
settings; recount `average_rating`/`review_count`/`rating_counts` on approve; admin Reviews screen
(approve/spam/trash); `catalog_visibility`, `featured`, hide-out-of-stock in `query_spec`; product
search incl. SKU; `shop_attribute_lookup` + facet counts for the HUSKY port; `product_brand`
(SHOULD).

Acceptance: 35 demo reviews on 17 products imported with ratings, averages equal to WC
`average_rating`; "Sort by average rating" order matches; a hidden product is not in shop/search but
reachable by URL; "search only" product appears only in search; with verified-only on, a guest
review is refused (403, no row written); review text with `<script>` is stored/rendered inert.

### Stage 3 — Variable and grouped products

P6 (product data box + variations editor). Variations with own price/stock/SKU/image/weight/dims;
generate all combinations (MCP + admin); default attributes; `min_price`/`max_price`; variable
add-to-cart form (template function `variations`); "any" attributes; grouped children list and range.

Acceptance: a T-shirt with Color × Size (6 variations) shows a "from–to" price, selecting attributes
updates price/stock/image, an unavailable combination is disabled; variation without price is not
purchasable; parent stock status follows variations; grouped product shows children with their own
quantity inputs.

### Stage 4 — Cart

P1 (visitor session + guest CSRF). `shop_sessions`, routes `cart_*`, mini-cart fragment,
`cart_totals` pipeline (items, rounding, total only), cart page and empty cart, cross-sells, notices,
persistent cart + merge on login, `cleanup_sessions` cron, ajax add to cart on archives,
redirect-after-add setting.

Acceptance: guest adds 2 items → cookie set only now; catalog pages before that set no cookie;
quantity update, remove, undo; adding the same product twice merges lines; sold-individually stays 1;
adding more than stock is refused with WC-like message; a forged `price` field in the request has no
effect (input schema cuts it, test asserts total); mutating request without nonce → 403; session
expires after 48 h (clock mock) and cron deletes it; login merges carts.

### Stage 5 — Checkout, orders, offline payments, stock, emails

P2, P3. Checkout form (fields, countries/states JSON, guest/account creation, terms), `checkout_place`
(revalidate, recompute, create order + items in one batch, reserve stock, hold coupons), gateways
BACS/cheque/COD via `shop_process_payment`, order-received page with key, order-pay page, status
machine §4.3 with flags, stock reduce/restore, low/no-stock notifications, cron `cancel_unpaid`,
emails (new order, on-hold, processing, completed, cancelled admin, failed admin, customer note),
email settings and templates.

Acceptance: guest pays by cheque → order on-hold, stock reduced once, admin + customer emails sent
(mail mock), thank-you page shows BACS/cheque instructions; COD → processing; two concurrent checkouts
for the last unit → exactly one order succeeds (test with real DB in the container); unpaid pending
order is cancelled after `hold_stock_minutes` and its stock and reservation released; status changed
twice to processing reduces stock once; order-received without key → 404; with key after 10 minutes
from another visitor → email form; totals in order equal the sum of items.

### Stage 6 — Order admin, refunds, My Account

P6 (order boxes), P7 (columns). Orders list with views/counts/search/bulk actions; order edit (items,
addresses, notes, actions, recalculate); manual refunds with restock; refunded status; resend emails;
My Account (dashboard, orders, view-order, edit addresses, edit account, logout), account menu filter,
order tracking (SHOULD), `shop_manager` role.

Acceptance: partial refund of 1 of 2 items with restock → stock +1, refund row, customer
"partially refunded" email; second refund for the rest → status refunded; refund over remaining → 422;
customer A cannot open customer B's `view-order/{id}` (404 identical to missing id); address edit
needs nonce; admin bulk "mark completed" fires one status change per order.

### Stage 7 — Coupons

`shop_coupon` type, admin screens, `discounts` stage, validation steps (§2.6), usage counting with the
status rules, holds, per-user/email limits, free-shipping coupons (used in stage 8).

Acceptance: table-driven tests for every validation step with WC messages; percent / fixed cart /
fixed product on a 3-line cart produce WC-equal totals (fixtures computed on the live WC copy — read-only
cart totals via the Store API on a test product is acceptable only with owner approval, otherwise
hand-computed fixtures); sequential on/off difference; usage limit 1 with two simultaneous checkouts →
one succeeds; coupon apply rate limit returns 429.

### Stage 8 — Shipping

Zones, regions, method instances (flat rate with safe formula, free shipping, local pickup), shipping
classes, `shipping_rates` pipeline, calculator on cart, chosen method in session, hide when free,
COD "enable for methods".

Acceptance: zone order and postcode wildcard/range matching tests; flat rate `10 + [qty] * 2` and
`[fee percent="10" min_fee="2"]` evaluated without eval; class costs per class vs per order; free
shipping "min amount OR coupon" in both currencies; formula with unknown token is rejected at save.

### Stage 9 — Taxes

Tax classes and rates tables + admin + CSV import, location matching (priority, compound, shipping),
incl/excl prices and display, `price.tax` stage, `tax` stage of `cart_totals`, itemized/single display,
VAT exempt (SHOULD).

Acceptance: fixtures from WC's own unit cases for inclusive/exclusive and compound rates; round per line
vs at subtotal; shop display incl/excl with suffix; order stores tax lines per rate; tax off → no tax
lines.

### Stage 10 — Downloads, reports, import/export, GDPR

Downloadable products, permissions on processing/completed, download route with token, limits and
expiry, downloads log retention; basic sales report and dashboard widget; product CSV import/export;
personal data export/erase and retention cleaner.

Acceptance: a virtual+downloadable order completes on payment (no processing); download limit 2 → third
download 403; expired link 403; report totals equal the sum of orders in the period; erase request
anonymises orders per settings.

---

## 7. What the live demo shop actually uses

Read on 2026-10-26 from http://127.0.0.1:8270 (WC REST GET, admin and front pages).

| Area | Live data | Needed for transfer |
|---|---|---|
| Products | 48, all `publish`, **all type `external`** (47 with an Amazon affiliate URL `…?tag=realmag777sto-20`, product 1816 with an empty URL), default button text "Buy product"; SKU `sku-<id>` on all; weight + L×W×H on all (kg, cm); 1 image each, no gallery; short description on all; `manage_stock` off, all `instock`; sale price on 4 (no schedule); featured 2; `reviews_allowed` on all; downloadable flag on 3 without files (meaningless for external) | stage 1 |
| Variations | 4 orphan `product_variation` posts; 2 products have Color/Size flagged "used for variations" but are external (former variable products) | drop the orphans; keep the flags |
| Attributes | 5 global: `pa_collection`, `pa_color`, `pa_season`, `pa_size`, `pa_tissue_density_range` (type select, order by menu_order, archives on); used by all 48 products; no local attributes | stage 1 (P4) |
| Taxonomies | `product_cat` 22 terms (hierarchy, images on 21: Clothing → Man/Wooman → …), `product_tag` 8 terms (45 products), custom taxonomy `brand` (Custom Post Type UI) 10 terms, WC `product_brand` empty | stage 1; `brand` = site taxonomy declared by the theme/site or mapped to `product_brand` (owner) |
| Linked products | up-sells on 31, cross-sells on 36 (cross-sells only show in the cart) | stage 1 (upsells), stage 4 (cross-sells) |
| Reviews | 35 approved reviews on 17 products, 0 verified; `rating_count` set on 42 products; settings: reviews on, rating required, "verified owners only" on. Star ratings show in the shop loop; the product page shows only the Description and Additional information tabs (no Reviews tab — probably the "Disable Comments" plugin, not verified) | stage 2 |
| Shop page | `/shop/`, 12 per page, `columns-3`, 4 pages, breadcrumbs, sorting select with popularity / rating / latest / price / price-desc and "price" selected, no "Default sorting" option in the select (changed by a plugin or theme, not verified which) | stage 1 |
| Cart / checkout / account | pages 5/6/7 with the classic shortcodes; cart empty; no mini-cart in the header (no `cart-contents` element); menu links to Cart and My account; my-account shows the login form, registration off; guest checkout on | stages 4–6, not required for a catalog-only transfer since every product is external |
| Orders | 6 historical guest orders (3 on-hold / cheque, 3 cancelled / PayPal), USD, no shipping, tax, coupons or refunds; line items reference products that no longer exist; WOOCS order meta `_woocs_order_rate`, `_woocs_order_base_currency` | optional import as read-only orders after stage 5 (or keep in the WP backup only) |
| Customers | 6 users (2 administrators, 4 subscribers) | core users |
| Payments | BACS, cheque, COD enabled; PayPal disabled | stage 5 |
| Shipping | one zone ("Locations not covered…") with **no methods** | none |
| Taxes | disabled; classes standard / reduced / zero, no rates | none |
| Coupons | enabled, 0 coupons | none |
| Store settings | currency USD, symbol right (`25.00$`), 2 decimals, `,` thousands, `.` decimal; base country GB; sell to all; units kg/cm; hold stock 60 min; stock emails to the owner's address | core currency settings + `shop_*` settings |
| Other plugins on products | HUSKY filter (`woocommerce-products-filter` 3.4.5, SEO URLs `/shop/swoof/brand-…/`), WOOCS 1.5.3 (USD only; fixed geo prices `_woocs_*_geo` on 9 products), WOOT tables + attachments/compare/favourites, WOOBE bulk editor, Essential Grid meta `eg_*`, Yoast meta, `inpost_gallery_data`, `_wprust_*` meta from the Telegram bot | separate ports / drop; WOOCS geo prices = core multi-currency feature or LATER |

Conclusion: the demo is a **catalog of external products** with attributes, categories, tags, a brand
taxonomy, ratings and linked products. Stage 1 (+ stage 2 for ratings and reviews, + the HUSKY
filter port on top of `pa_*`/facets) is enough to transfer demo.products-filter.com. Cart, checkout and
orders are present but not used by the current catalog.

---

## 8. Not verified / open questions

1. Why the live product page has no Reviews tab although reviews are enabled (assumed: Disable
   Comments plugin).
2. Which plugin removes "Default sorting" and selects "price" on `/shop/` (HUSKY or the child theme).
3. WooCommerce numbers come from the development build 11.3.0-beta.1 (unversioned zip); the live site runs
   11.1.0. Behaviour described here did not differ in the files compared (session handler, stock
   functions, emails), but no diff of the two versions was made.
4. Behaviour was read from code only; no WooCommerce cart/checkout was exercised (the demo must not
   get orders). Totals fixtures for stages 7 and 9 need either a separate WC sandbox or hand-computed
   cases (owner to decide).
5. Core prerequisites P1–P8 are proposals; their exact API is for the core owner.
6. Whether the custom `brand` taxonomy of the live site becomes `product_brand` or stays a site
   taxonomy.
7. Whether orders should be posts (`shop_order` content type, admin list for free) or a dedicated table
   set; this spec keeps posts + tables for items, like WC with HPOS off, because the core list screens
   and query engine work on content types.
