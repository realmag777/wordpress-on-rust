# MCP tools

Scopes: `admin` = administrator key only; `executor` = grantable through executor profiles; `public` = may appear in public channels (read-only).

| Tool | Scope | Read-only | Capability | Plugin | Description |
|---|---|---|---|---|---|
| `system.get` | executor | true | read |  | Read system.json: composition, order, settings of the site. Start here. |
| `system.constitution` | executor | true | read |  | Read CONSTITUTION.md: laws and concepts of WP Rust. |
| `system.status` | executor | true | read |  | Core version, uptime, plugins, theme, providers, pending updates. |
| `skills.list` | executor | true | read |  | List skills (instructions for agents) from the skills folder. |
| `skills.get` | executor | true | read |  | Read one SKILL.md. |
| `logs.read` | admin | true | manage_options |  | Read the system log. |
| `security.journal` | admin | true | manage_options |  | Read the security journal. |
| `mcp.journal` | admin | true | manage_mcp |  | Read the MCP journal: who, what, when. |
| `content.find` | executor | true | edit_posts |  | Query posts of any content type (query engine spec: type, status, search, meta, tax, order, limit, page, facets). |
| `content.get` | executor | true | edit_posts |  | Get one post with meta and terms. |
| `content.create` | executor | false | edit_posts |  | Create a post: {type, title, content, excerpt, status, slug, date, meta:{}, terms:{taxonomy:[...]}, lang}. |
| `content.update` | executor | false | edit_posts |  | Update a post: {id, ...fields like content.create}. |
| `content.delete` | executor | false | delete_posts |  | Move a post to the trash, or delete it for good with force=true. |
| `taxonomy.list` | executor | true | read |  | List terms of a taxonomy. |
| `taxonomy.save` | executor | false | manage_categories |  | Create or update a term: {taxonomy, id?, name, slug?, parent?, description?, meta?: {declared term field: value \| null}}. |
| `taxonomy.delete` | executor | false | manage_categories |  | Delete a term. |
| `comments.list` | executor | true | edit_posts |  | List comments (newest first): {post_id?, status?: all\|approved\|hold\|spam\|trash, type?: comment\|review, search?, page?, per_page?}. 'hold' = awaiting moderation. |
| `comments.moderate` | executor | false | moderate_comments |  | Moderate a comment: {id, action: approve\|unapprove\|spam\|unspam\|trash\|untrash\|delete}. delete is permanent. |
| `comments.reply` | executor | false | moderate_comments |  | Reply to a comment (or comment a post) as the acting user: {post_id, parent_id?, content}. Published at once. |
| `comments.update` | executor | false | moderate_comments |  | Edit a comment: {id, content?, author?, author_email?, author_url?}. |
| `content_types.list` | executor | true | read |  | All content types (core, theme, plugins, site) with supports, taxonomies, URL slug and owner. Types with owner 'site' can be changed. |
| `content_types.save` | admin | false | manage_options |  | Create or change a site content type (stored in system.json, applied by a graceful restart in a few seconds): {id, label, singular?, public?, hierarchical?, has_archive?, rewrite_slug?, supports?: [title, editor, excerpt, thumbnail, author, revisions, comments, custom-fields, page-attributes], taxonomies?: [...], menu_icon?: dashicons-*, menu_position?, is_new}. |
| `content_types.delete` | admin | false | manage_options |  | Delete a site content type from system.json (its posts stay in the database). |
| `taxonomies.list` | executor | true | read |  | All taxonomies with their content types, URL slug, owner and term count. Taxonomies with owner 'site' can be changed. (Terms: taxonomy.list.) |
| `taxonomies.save` | admin | false | manage_options |  | Create or change a site taxonomy (system.json, graceful restart): {id, label, singular?, hierarchical?, object_types: [content type ids], rewrite_slug?, public?, show_admin_column?, is_new}. |
| `taxonomies.delete` | admin | false | manage_options |  | Delete a site taxonomy from system.json; delete_terms=true also deletes its terms. |
| `media.upload` | executor | false | upload_files |  | Upload a file: {filename, data_base64, alt} (rules of system.json media apply; alt is required). |
| `media.list` | executor | true | upload_files |  | List media library items. |
| `settings.get` | admin | true | manage_options |  | Read a settings group (general, reading, media, permalinks, or a plugin group). Secrets are hidden. |
| `settings.set` | admin | false | manage_options |  | Change a declared setting: {group, key, value}. |
| `users.list` | admin | true | list_users |  | List users. |
| `users.create` | admin | false | create_users |  | Create a user: {login, email, role, password?}. |
| `users.update` | admin | false | edit_users |  | Update a user: {id, email?, role?, display_name?, password?}. |
| `users.delete` | admin | false | delete_users |  | Delete a user: {id, reassign?}. |
| `plugins.list` | executor | true | read |  | Plugins in system.json with order, version, roles; plugins available in plugins/. |
| `plugins.enable` | admin | false | activate_plugins |  | Enable a plugin in system.json (after its tests pass). Requires a rebuild. |
| `plugins.disable` | admin | false | activate_plugins |  | Disable a plugin in system.json. Requires a rebuild. |
| `plugins.build` | admin | false | update_plugins |  | Run `wprust build` (checks, tests, compile, build.lock, migrations). |
| `themes.list` | executor | true | read |  | Installed themes and the active one. |
| `themes.activate` | admin | false | switch_themes |  | Activate a theme in system.json. Requires a rebuild when the theme has a Rust part. |
| `keys.issue` | admin | false | manage_mcp |  | Issue a temporary executor key: {profile, ttl_hours, label}. The key is shown once. |
| `keys.list` | admin | true | manage_mcp |  | List MCP keys (never the keys themselves). |
| `keys.revoke` | admin | false | manage_mcp |  | Revoke an executor key. |
| `channels.list` | admin | true | manage_mcp |  | Public channels and whether they are open. |
| `channels.open` | admin | false | manage_mcp |  | Open a public channel. |
| `channels.close` | admin | false | manage_mcp |  | Close a public channel. |
| `shortcodes.list` | executor | true | read |  | All registered shortcodes with their attribute schemas. |
| `cron.list` | admin | true | manage_scheduler |  | Scheduler jobs, next and last runs. |
| `cron.run` | admin | false | manage_scheduler |  | Run a scheduler job now. |
| `currencies.list` | executor | true | read |  | Currencies, base currency, rates and display settings. |
| `currencies.set` | admin | false | manage_currencies |  | Add or change a currency: {code, rate?, symbol?, position?, decimals?, auto_update?}. Adding writes system.json. |
| `knowledge.get` | executor | true | read |  | Read the knowledge library of this site (knowledge/): file = README.md, roles.md, hooks.md, content.md, templates.md, mcp.md, rest.md, routes.md, users.md, plugins.md or knowledge.json |
| `redirects.list` | executor | true | manage_options |  | List redirects (source, target, code, hits). |
| `redirects.save` | admin | false | manage_options |  | Create or change a redirect: {source: /old/, target: /new/ or URL, code: 301\|302\|307\|308\|410}. |
| `redirects.delete` | admin | false | manage_options |  | Delete a redirect by id. |
| `seo.not_found` | executor | true | manage_options |  | The 404 journal with redirect suggestions. |
| `seo.audit` | executor | true | manage_options |  | Crawl the site and report SEO problems (titles, descriptions, H1, alt, image sizes, broken links, redirect chains, sitemap). Run after theme changes, mass edits and implementations. |
| `maintenance.set` | admin | false | manage_options |  | Maintenance mode on/off (the front answers 503 with Retry-After). |
| `snapshots.create` | admin | false | manage_options |  | Take a database snapshot before a data-changing action. |
| `snapshots.list` | admin | true | manage_options |  | List database snapshots. |
| `snapshots.restore` | admin | false | manage_options |  | Restore a database snapshot (rolls data back). |
| `remote.status` | admin | true | manage_options |  | The remote instance this home instance manages (URL, roles, versions, connection). |
| `remote.call` | admin | false | manage_options |  | Call a tool of the remote instance through its management API: {tool, arguments}. |
| `shipping.zones` | admin | true | manage_options | shop | Shipping zones in order with their regions and method instances (settings included). |
| `shipping.save_zone` | admin | false | manage_options | shop | Create or update a zone: {id? (0 = rest of the world), name, sort?, regions: "UA, PL, UA:30, EU, 650*, 65000...65999", methods?: [{instance_id?, method_id: flat_rate\|free_shipping\|local_pickup, enabled?, settings: {title, cost: "10 + [qty] * 2", class_costs: {slug: formula}, no_class_cost, calc_type: class\|order, requires: ""\|coupon\|min_amount\|either\|both, min_amount}}]}. Formulas with unknown tokens are refused (422); amounts in the base currency. |
| `tax.rates` | admin | true | manage_options | shop | Tax classes and every tax rate (country, state, postcodes, cities, rate %, name, priority, compound, shipping, class). |
| `orders.payment_complete` | admin | false | edit_posts | shop | Marks an order paid (date paid, transaction id): processing, or completed when every line is virtual and downloadable; grants the downloads. {id, transaction_id?} |
| `reports.sales` | admin | true | edit_posts | shop | Sales of a period: {from: "YYYY-MM-DD", to: "YYYY-MM-DD"} → orders, items, gross / net / refunds / coupons / shipping / taxes per currency, top products. |
| `products.export_csv` | admin | true | edit_posts | shop | The products as CSV (WooCommerce columns: ID, Type, SKU, Name, Published, Short description, Description, Regular price, Sale price, Categories, Tags, In stock?, Stock, Weight, Length, Width, Height). |
| `products.import_csv` | admin | false | edit_posts | shop | Imports a product CSV with the export columns: rows with an existing ID or SKU update that product, the others create products. {csv} |
| `shop.personal_data_export` | admin | true | manage_options | shop | Personal data the shop keeps for an email address: orders with billing data and items, saved addresses, downloads. {email} |
| `shop.personal_data_erase` | admin | false | manage_options | shop | Erase request for an email address: orders anonymised and downloads removed as the shop_accounts settings allow. {email} |
| `tax.save_rates` | admin | false | manage_options | shop | Replaces the rates of a tax class: {class: "" (standard) \| "reduced-rate" \| "zero-rate", rates: [{country, state?, postcodes?: ["650*"], cities?, rate: "20", name, priority?, compound?, shipping?}]}. All rows are validated first. |
| `shipping.delete_zone` | admin | false | manage_options | shop | Deletes a zone and its methods: {id}. |
| `coupons.list` | admin | true | edit_posts | shop | All coupons with type, amount, usage and expiry. |
| `coupons.save` | admin | false | edit_posts | shop | Create or update a coupon by code (unique, case-insensitive): {id?, code, discount_type: percent\|fixed_cart\|fixed_product, amount, date_expires?, individual_use?, exclude_sale_items?, free_shipping?, minimum_amount?, maximum_amount?, product_ids?, excluded_product_ids?, product_categories?, excluded_product_categories?, email_restrictions?: ["*@example.com"], usage_limit?, usage_limit_per_user?, limit_usage_to_x_items?, description?, status?}. Amounts in the base currency. |
| `coupons.delete` | admin | false | edit_posts | shop | Deletes a coupon: {id}. |
| `orders.refund` | admin | false | edit_posts | shop | Manual refund of an order: {id, lines?: [{item_id, qty}], amount? (default: the value of the lines), reason?, restock? (default true)}. The amount may not exceed what is left; a full refund sets the status refunded. |
| `orders.get` | executor | true | edit_posts | shop | One order with status, totals, billing, payment method, line items and notes: {id}. Personal data: executor/admin keys only. |
| `orders.set_status` | admin | false | edit_posts | shop | Change an order status (pending, processing, on-hold, completed, cancelled, refunded, failed) with its side effects (stock, sales, emails): {id, status, note?}. |
| `catalog.search` | public | true | public | shop | Search published products by words in the title, description or SKU. At most 20 products with price (display currency of the site) and stock state. |
| `catalog.filter` | public | true | public | shop | Filter products: category/brand/tag (slug), attributes {pa_color: ["red"]}, price range (base currency), on sale, in stock, featured, sorting, paging. At most 20 per page. |
| `catalog.product` | public | true | public | shop | One published product with its attributes, categories and brands. |
| `attributes.list` | executor | true | edit_posts | shop | Global product attributes (taxonomies pa_*) with their terms. |
| `attributes.save` | admin | false | manage_options | shop | Create or rename a global attribute and add terms: {name (slug, max 28: color), label, terms?: ["Red", "Blue"]}. A new attribute is applied by a graceful restart (a few seconds). |
| `products.save` | admin | false | edit_posts | shop | Create or update a product: {id?, title, slug?, status?, content?, excerpt?, type: simple\|external\|variable\|grouped, price, sale_price?, sale_from?, sale_to?, sku?, stock_status?, manage_stock?, stock?, weight?, length?, width?, height?, featured?, catalog_visibility?, product_url?, button_text?, categories?: [names or slugs], tags?, brands?, attributes?: {pa_color: ["Red"]}, image_id?, gallery?: [media ids], upsell_ids?, cross_sell_ids?, menu_order?, variation_attributes?: [pa_color] (attributes used for variations), hidden_attributes?: [pa_size] (kept off the product page, still filterable), default_attributes?: {pa_color: "red"}, children?: [ids] (grouped), sold_individually?, virtual?, downloadable?, downloads?: [{id?, name, media_id}], download_limit?, download_expiry? (days), tax_status?, tax_class?}. Prices are in the base currency. |
| `reviews.save` | admin | false | moderate_comments | shop | Add a product review: {product_id, author, email?, content, rating 1-5, created? (Y-m-d H:i:s UTC), status? approved\|hold, verified?}. Recounts the product rating. |
| `variations.list` | executor | true | edit_posts | shop | Variations of a variable product with their attributes, prices, SKU and stock: {product_id}. |
| `variations.generate` | admin | false | edit_posts | shop | Creates every missing combination of the attributes used for variations (max 50): {product_id}. |
| `variations.save` | admin | false | edit_posts | shop | Create or update a variation: {id? \| product_id, attributes?: {pa_color: "red", pa_size: ""} ("" = any), price?, sale_price?, sale_from?, sale_to?, sku?, manage_stock?, stock?, stock_status?, backorders?, weight?, length?, width?, height?, image_id?, variation_description?, status?: publish\|private, menu_order?}. Prices in the base currency. |
| `variations.delete` | admin | false | edit_posts | shop | Deletes a variation: {id}. |
| `orders.read` | executor | true | edit_others_posts | telegram-shop | Orders of the shop for a support agent: one order by id, or the latest orders (at most 20), optionally by status. |
| `currency_switcher.rates_fetch` | admin | false | manage_currencies | currency-switcher | Fetch exchange rates from the sources set per currency (NBU, Privatbank). apply=false is a dry run that only shows old/new rates and the change. |
| `currency_switcher.rate_log` | executor | true | manage_currencies | currency-switcher | Last fetched rates with their status (ok, rejected, failed). |
| `currency_switcher.fixed_prices_set` | admin | false | edit_posts | currency-switcher | Set or remove a fixed price of a product in a non-base currency: {id, currency, regular: "1299" \| null, sale?: "1199" \| null}. null removes. |
| `catalog.currencies` | public | true | public | currency-switcher | Currencies a visitor can choose, with symbol and rate to the base currency. |
| `catalog.prices` | public | true | public | currency-switcher | Prices of products in a currency: {ids: [..] (max 20), currency}. |
| `catalog.filter_schema` | public | true | public | product-filter | The filters a visitor sees on the shop (form 1 by default): URL params, labels, values with product counts, price range. Use them with catalog.filter (attributes {pa_x: [values]}, category, brand, min_price, max_price, in_stock, on_sale). |
| `product_filter.forms_list` | executor | true | edit_posts | product-filter | Filter forms with their items and shortcodes. |
| `product_filter.form_save` | admin | false | manage_options | product-filter | Create or change a filter form: {id?, name, content_type (product), items: [{key (taxonomy id like pa_color, or price, weight, stock_status...), source: tax\|price\|meta\|stock\|sale\|featured\|search, view: checkbox\|radio\|select\|color\|label\|range\|toggle\|text, label?, logic?: or\|and\|not_in}]}. |
| `product_filter.form_delete` | admin | false | manage_options | product-filter | Delete a filter form by id. |
| `bulk.fields` | executor | true | edit_posts | bulk-editor | Fields of products the bulk editor can change, with their kind and the actions each kind accepts. |
| `bulk.preview` | executor | true | edit_posts | bulk-editor | Dry run of an operation on the products of a filter: {filter: {search?, category?, brand?, status?, ids?, min_price?, max_price?, on_sale?, stock_status?}, op: {field, action, value?, search?}}. Returns count (pass it as confirm_count to bulk.apply) and a sample of before/after. Writes nothing. |
| `bulk.apply` | admin | false | edit_posts | bulk-editor | Apply an operation (same input as bulk.preview) plus confirm_count = the count of the preview. Every change goes to the history; bulk.rollback undoes the batch. |
| `bulk.rollback` | admin | false | edit_posts | bulk-editor | Undo a batch of changes (puts the old values back). |
| `bulk.history` | executor | true | edit_posts | bulk-editor | Last batches of changes: who, when, how many, rolled back or not. |
| `page_cache.flush` | admin | false | manage_options | page-cache | Removes every cached page (normally not needed: pages expire on any content change). |

