# shop — catalog, variations, cart, checkout, orders, refunds, My Account, coupons, shipping, taxes, downloads, reports (stages 1–10)

WooCommerce features rebuilt for WP Rust (not a PHP port). Specification and stage plan:
`tasks/specs/woocommerce-features.md`. This is **stage 1: the catalog**.

## What it registers (plugin.json is the source of truth)

- Content types: `product` (archive `/shop/`, singles `/product/<slug>/` — `archive_slug` + `rewrite_slug`),
  `product_variation` (declared for stage 3), `shop_order` (admin "Orders"; used by telegram-shop until stage 5).
- Taxonomies: `product_cat` (`/product-category/…`), `product_tag` (`/product-tag/…`), `product_brand` (`/brand/…`)
  and the **pattern `pa_*`**: one taxonomy per row of the plugin table `attributes` (core feature
  `taxonomy_patterns`). A new attribute is applied by a graceful restart (`structure.reload`).
- Typed meta of products: type (simple/external/variable/grouped), regular and sale price (money, base
  currency), sale schedule, **computed** `active_price` / `on_sale` (kept by the `post_saved` action and the
  hourly job `scheduled_sales`), SKU, stock, weight and dimensions, featured, catalog visibility, upsells,
  cross-sells, external URL and button text, attributes, gallery, sales/rating counters.
- Price pipeline stage `price.base`: a sale outside its schedule is not applied.
- Filter `query_spec` on the main archive query of products: WooCommerce sorting (`?orderby=` menu_order,
  popularity, rating, date, price, price-desc), page size from the settings, catalog visibility, hide out of stock.
- Templates (a theme overrides them with files of the same name): `archive-product.html`,
  `taxonomy-product_cat|product_tag|product_brand.html`, `single-product.html`, `shop/loop.html`.
- Template functions: `price_html(product)`, `add_to_cart(product, loop=true)`, `product_attributes(product)`,
  `product_gallery(product)`, `related_products(product, limit=4)`, `upsell_products(product)`, `shop_orderby()`.
- Shortcode `[products limit="4" columns="4" category="slug" tag="" ids="1,2" orderby="popularity" on_sale="1" featured="1"]`.
- MCP: public `catalog.search`, `catalog.filter`, `catalog.product` (closed output schemas, no stock
  quantities); executor `attributes.list`; admin `attributes.save`, `products.save`.
- Admin: Products > Attributes (add/edit/delete global attributes, links to their terms), Products > Settings.

## Import of a WooCommerce catalog

`node tools/import-wc-demo.mjs --src http://127.0.0.1:8270 --db husky-demo-db-1` reads the Store API and the
WordPress database of the source site and writes through the MCP admin tools (idempotent by slug).
Amounts are kept; the currency is the WP Rust base currency.

## Stage 2 (done): reviews and ratings

Reviews are core comments of type `review` with comment meta `rating` (1–5) and `verified`. The front form
(`shop/reviews.html`) posts to the core `/comment-post`; the filter `comment_pre_save` makes it a review, requires a
rating (setting) and refuses when reviews are off or only verified owners may review (no orders before stage 5).
The action `comment_changed` recounts `average_rating`, `review_count`, `rating_counts` of the product (approved
reviews only). Stars: template function `rating_html(product)` (CSS classes, no inline styles). Moderation:
Comments screen, filter "Reviews". MCP admin `reviews.save` (import). Catalog visibility and hide-out-of-stock
are applied to the shop, taxonomy archives and search.

## Stage 3 (done): variable and grouped products

- Variations are `product_variation` posts (parent = product) with their own price, sale (and schedule), SKU,
  stock (managed or status), weight, dimensions, image (`image_id`), description, enabled/disabled
  (`publish`/`private`). `variation_attributes` = `{pa_color: "red", pa_size: ""}`, "" = any value.
- `products.save` `hidden_attributes: ["pa_size"]` clears the `visible` flag (WooCommerce "Visible on the product
  page" unchecked): the terms stay on the product for filters and archives, the "Additional information" tab skips them.
- Attributes "used for variations" are flags in the product's `attributes` list; `default_attributes` preselect
  the form. Generate all combinations: MCP `variations.generate` or the admin page **Products → Variations**
  (`plugin?page=shop-variations&product=ID`: axes, defaults, generate, add, edit table, remove). There is no
  "Product data" box with JS yet (core P6), so the variations live on that page.
- After any save the parent gets `min_price`, `max_price`, `price_range_ids`, `active_price` (= min, for
  sorting and the filter), `on_sale` and a stock status derived from its variations (in stock if any is).
  Grouped products (`children` = product ids) do the same from their children.
- Price display: "min – max" range (`wc_format_price_range`); the `price.base` stage gives a parent its min price.
- Front forms (templates `shop/add-to-cart-{simple,variable,grouped}.html`, overridable by the theme):
  the variable form carries the variation matrix (`variations(post)`: no stock numbers), `shop.js` matches the
  choice, shows price, stock, SKU and image, disables options without an available variation; a variation
  without a price is not purchasable. Loop buttons: "Select options" / "View products".
- Forms post to `/shop/cart/add` (stage 4).

## Stage 4 (done): cart

- Core P1: routes declared with `"visitor": "start"` get a visitor id; the core sets the cookie `bs_visitor`
  (256-bit random, HttpOnly, SameSite=Lax, a week) only then — catalog views set no cookie. Such routes are
  checked for same origin (Origin / Referer) instead of a nonce. `page-cache` skips visitors with the cookie.
- Sessions: table `sessions` (`v:<visitor>` or `u:<user id>`), 48 h for guests, 7 days for users; the first
  request after login merges the guest cart into the user's cart; cron `cleanup_sessions` every 12 h.
- Routes: `POST /shop/cart/add` (product_id, variation_id, quantity, attribute_<key>, quantity[<child>] for
  grouped, `ajax=1` → JSON), `POST /shop/cart/update` (cart[<key>][qty], remove=<key>), `POST /shop/cart/undo`,
  `GET /shop/cart/fragment` (count). Prices are never read from the request.
- WooCommerce validation and messages: purchasable, variation attributes, out of stock, stock limit (lines of the
  same item counted together), sold individually; lines that can no longer be bought leave with a notice.
- Page: `[shop_cart]` (alias `[woocommerce_cart]`), a *request* shortcode (core: expanded when the page is shown,
  with the visitor, after the content sanitizer). Header link `cart_count()`, notices `shop_notices()`, archive
  "Add to cart" forms sent by shop.js without a page load, cross-sells on the cart page.

## Stage 5 (done): checkout, orders, offline payments, stock, emails

- Core P2/P3: host `meta.add` (atomic integer change refused below a floor), `table.insert_many` (one
  transaction), `random.token`.
- `[shop_checkout]` (alias `[woocommerce_checkout]`): WooCommerce billing fields and messages, order notes, order
  review, BACS / cheque / COD (settings `shop_gateway_*`), terms checkbox when `terms_page_id` is set.
- `POST /shop/checkout`: recomputes the cart, takes managed stock atomically (rollback on failure — the last unit
  goes to exactly one buyer), creates the private `shop_order` post + `order_items` in one batch, key
  `bso_<24 hex>`; BACS/cheque → on-hold, COD → processing.
- Status side effects (`orders::set_status`, spec §4.3), idempotent by flags: stock reduce/restore
  (`stock_reduced`), sales (`recorded_sales`), admin "New order" once (`new_order_email_sent`), customer mails
  (received, completed, cancelled), admin cancelled/failed mails, low / out of stock mails, order notes.
- Order-received: `/checkout/?order-received=ID&key=KEY` (constant-time key check); after 10 minutes or for
  another visitor the billing email is asked (`POST /shop/order/verify-email`). Cron `cancel_unpaid` (every
  5 minutes) cancels unpaid checkout orders older than `hold_stock_minutes`.
- MCP `orders.get` (executor), `orders.set_status` (admin).

## Stage 6 (done): order admin, refunds, My Account

- **Orders** screen (plugin page `plugin?page=shop-orders`, like WooCommerce HPOS): status views with counts, search
  (#id, billing name, email), bulk status changes (one change + note per order), edit view (status, billing, items,
  totals, order actions to resend mails, notes private / to customer), manual refunds per line with restock.
- Refunds: table `refunds`; the amount may not exceed what is left (422); mails "partially refunded" / "refunded";
  a full refund sets `refunded`. MCP `orders.refund`. Action `shop_order_refunded`.
- `[shop_my_account]` (alias `[woocommerce_my_account]`): login form posting to the core `/customer-login`
  (staff accounts refused there; the admin address never appears on the site), Dashboard, Orders, view order
  (another customer's order answers exactly like a missing id), Addresses (user meta `billing` / `shipping`,
  prefill the checkout), Account details (core `users.update_account`, password change needs the current one),
  Log out. Sections by `?view=`. The core toolbar is shown to staff only.
- Not done: the `shop_manager` role and the `edit_shop_orders` capability (the screens use `edit_posts`);
  order tracking form.

## Stage 7 (done): coupons

- `shop_coupon` posts (title = code, case-insensitive, unique), edited in the typed Fields box or MCP
  `coupons.save` / `coupons.list` / `coupons.delete`: percent, fixed cart, fixed product; expiry, minimum /
  maximum spend, products and categories (included / excluded), exclude sale items, allowed emails (`*@domain`),
  usage limit (total, per user, X items), individual use.
- Totals (`totals.rs`): percent per line rounded half-down, fixed cart split by line weight with the remainder cents
  one by one, fixed product × quantity capped at the line, sequential or not (setting). Unit tests with the
  hand-computed WooCommerce fixtures.
- `POST /shop/cart/coupon` (apply / remove, 20 per minute per address), WooCommerce messages, coupons checked again
  on every view; at checkout the buyer checks (email, per-user limit) and the usage is taken atomically (core
  `meta.add` with a ceiling: usage limit 1 → one order); the order stores coupon lines and `discount_total`;
  cancelled / failed orders give the uses back.

## Stage 8 (done): shipping

- Zones (table `shipping_zones`, matched in order; regions: countries `UA`, states `UA:30`, continents `EU`,
  postcodes `650*` / `65000...65999`; a zone with postcodes needs the location and a postcode) and zone 0 for the
  rest of the world. Method instances (table `shipping_methods`): flat rate (cost formula with `[qty]`, `[cost]`,
  `[fee percent min_fee max_fee]`, parsed — never eval; unknown tokens refused when saving; class costs per class or
  per order), free shipping (none / coupon / minimum / either / both, minimum in the base currency converted), local
  pickup. Shipping classes = taxonomy `product_shipping_class`.
- Screen **Orders → Shipping** (`plugin?page=shop-shipping`), MCP `shipping.zones` / `save_zone` / `delete_zone`.
- Cart: shipping row with the rates, the calculator (country, state, postcode), the chosen rate in the session
  (`POST /shop/cart/shipping`); checkout ships to the billing address, refuses a missing or unavailable method;
  the order stores a shipping line and `shipping_total`. COD "enable for shipping methods". Option "hide other
  methods when free shipping is available". Without any configured method the shop does not ship (as the demo).

## Stage 9 (done): taxes

- Rates (table `tax_rates`) per class (standard, `reduced-rate`, `zero-rate`; setting `shop_tax.classes`): country,
  state, postcodes (`650*`, ranges), cities, rate %, name, priority, compound, shipping. Matching like
  WC_Tax::find_rates (one rate per priority, specific rows first). Screen **Orders → Tax** with a CSV import
  (WooCommerce columns), MCP `tax.rates` / `tax.save_rates`.
- Maths like calc_exclusive_tax / calc_inclusive_tax with compound rates (unit tests on WooCommerce's own fixtures:
  9.99 → 1.998 / 1.665; 100 with 20 % + compound 10 % → 20 + 12 / 15.1515 + 9.0909). Rounding per line (half-up,
  half-down for inclusive prices) or at the subtotal (`round_at_subtotal`). Location: shipping/billing address of
  the session or the store base (`based_on`). Product `tax_status`, `tax_class`; shipping taxed with the rates
  marked "shipping" (class inherit/standard/slug).
- Totals: tax rows itemized or single; prices entered with tax show "(includes … VAT)". Orders store tax lines per
  rate, `cart_tax`, `shipping_tax`, `total_tax`, the tax of each line. Shop display incl./excl. tax through the
  core price stage `tax` (cart maths unaffected), price suffix. Taxes are off by default.

## Stage 10 (done): downloads, reports, CSV, personal data

- Downloadable products (`downloadable`, `downloads` = [{id, name, media_id}] of the media library, `download_limit`,
  `download_expiry` days). Paid orders (processing / completed) grant one permission per file with its own random
  token (table `download_permissions`, flag `download_permissions_granted`); `GET /shop/download/{token}` checks
  the order status, the expiry, the remaining downloads (optimistic decrement), logs (`download_log`) and redirects
  to the file (WooCommerce "redirect only": the file URL itself is public once known — no streaming in plugins).
  Links on the thank-you page, in My Account → Downloads and in the completed mail.
- `orders.payment_complete` (MCP): date paid, transaction id, processing — or completed when every line is virtual +
  downloadable (WooCommerce needs_processing). Action `shop_payment_complete`.
- Reports: **Orders → Reports** and MCP `reports.sales` (orders, items, gross / net / refunds / coupons / shipping /
  taxes per currency, top sellers); dashboard widget "Shop status" (core filter `admin_dashboard_widgets`).
- Product CSV: **Products → Import / Export** (paste to import; update by ID or SKU, else create), MCP
  `products.export_csv` / `products.import_csv`, `GET /shop/export/products.csv` (edit_posts; 413 above 64 KB, the
  plugin response limit — use MCP for big catalogs).
- Personal data: MCP `shop.personal_data_export` / `shop.personal_data_erase` (anonymise orders and remove downloads
  as `shop_accounts.erase_*_on_request` allow; totals stay for reports); daily job `retention` anonymises orders
  older than `retain_*_orders` ("6 months").
- Not done: a core Tools → Export/Erase Personal Data screen (MCP only), download log retention.

## Tests

`cargo test -p wprust-plugin-shop` (sale schedule, active price, sorting specs); end to end:
`node tools/e2e/shop.mjs` after the import (shop page, sorting, sale prices, single product, category archive),
`node tools/e2e/reviews.mjs` (stars, form, rating required, moderation, recount, inert HTML),
`node tools/e2e/shop-cart.mjs`, `node tools/e2e/shop-account.mjs`, `node tools/e2e/shop-coupons.mjs`, `node tools/e2e/shop-shipping.mjs`, `node tools/e2e/shop-tax.mjs`, `node tools/e2e/shop-downloads.mjs`, `node tools/e2e/shop-checkout.mjs`, `node tools/e2e/shop-variable.mjs` (variable T-shirt Color × Size, grouped bundle, admin page; demo products stay),
`node tools/check-wc-ratings.mjs` (ratings equal to the WooCommerce source: 47/48, the other is a stale WC counter).
