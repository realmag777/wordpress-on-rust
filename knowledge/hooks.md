# Hooks

| Hook | Kind | Payload | Defined by | Subscribers | Description |
|---|---|---|---|---|---|
| `admin_dashboard_widgets` | filter | json | core | shop | Extra dashboard widgets [{title, html}] |
| `asset_tags` | filter | html | core |  | Asset tags printed by the asset pipeline (minify/critical CSS plugins) |
| `body_class` | filter | json | core |  | List of body classes |
| `cache_invalidated` | action | object | core |  | Object cache tags were flushed: {tags} |
| `comment_changed` | action | object | core | shop | A comment was added, approved, unapproved, spammed, trashed, restored, edited or deleted: {id, post_id, post_type, type, status} |
| `comment_pre_save` | filter | object | core | shop | Front comment form, before storing: value {type, meta, error}, args {post_id, post_type, form, user_id}. Set type ("review"), meta to store with the comment, or error to refuse |
| `currency_rates_updated` | action | object | core | currency-switcher | Exchange rates changed: {codes, source} |
| `document_title` | filter | string | core |  | <title> of a front page |
| `footer_html` | filter | html | core |  | Extra markup printed before </body> (like wp_footer) |
| `head_html` | filter | html | core |  | Extra markup printed in <head> (like wp_head) |
| `init` | action | object | core |  | After all plugins are loaded |
| `login_redirect` | filter | string | core |  | URL after a successful login |
| `mail_sent` | action | object | core |  | A queued mail was delivered: {id, to, subject} |
| `media_uploaded` | action | post | core |  | After an attachment is created |
| `nav_menu_items` | filter | json | core |  | Items of a navigation menu |
| `order_created` | action | object | core |  | Shop plugins: {id, total, source} |
| `order_status_changed` | action | object | core |  | Shop plugins: {id, from, to} |
| `post_deleted` | action | object | core |  | After a post is deleted: {id, type} |
| `post_saved` | action | post | core | shop | After a post of any type is stored |
| `post_status_changed` | action | object | core |  | {id, type, from, to} |
| `post_view` | filter | post | core |  | Post object handed to templates |
| `product_price_display` | filter | money | core |  | Final price shown to the visitor |
| `query_spec` | filter | object | core | shop, product-filter | Query spec before execution |
| `seo_description` | filter | string | core |  | meta description of the page |
| `seo_jsonld` | filter | json | core |  | Extra JSON-LD nodes (schema_provider role): list of objects |
| `seo_title` | filter | string | core |  | <title> of the page (the core keeps canonical/robots) |
| `shop_order_refunded` | action | object | shop |  | After a refund: {order_id, refund_id, amount}. |
| `shop_order_status_changed` | action | object | shop | telegram-shop | After every order status change: {order_id, from, to, by}. |
| `shop_payment_complete` | action | object | shop |  | After a payment: {order_id, transaction_id}. |
| `the_content` | filter | html | core |  | Post content before output |
| `the_excerpt` | filter | html | core |  | Post excerpt before output |
| `the_title` | filter | string | core |  | Post title before output |
| `upload_filename` | filter | string | core |  | File name of an upload |
| `user_login` | action | object | core |  | {id, login} |
| `user_registered` | action | object | core |  | {id, login, email, role} |

