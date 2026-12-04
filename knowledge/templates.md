# Templates

## Template functions

| Function | Provided by |
|---|---|
| `query` | core |
| `post` | core |
| `term` | core |
| `terms` | core |
| `menu` | core |
| `widgets` | core |
| `option` | core |
| `meta` | core |
| `t` | core |
| `money` | core |
| `price` | core |
| `url` | core |
| `asset` | core |
| `user` | core |
| `site` | core |
| `pagination` | core |
| `body_class` | core |
| `head` | core |
| `footer` | core |
| `footer_scripts` | core |
| `breadcrumbs` | core |
| `breadcrumb_items` | core |
| `thumbnail` | core |
| `date` | core |
| `shortcode` | core |
| `add_to_cart` | shop |
| `add_to_cart_state` | shop |
| `cart_count` | shop |
| `grouped_children` | shop |
| `price_html` | shop |
| `product_attributes` | shop |
| `product_gallery` | shop |
| `rating_html` | shop |
| `related_products` | shop |
| `shop_notices` | shop |
| `shop_orderby` | shop |
| `shop_url` | shop |
| `upsell_products` | shop |
| `variations` | shop |
| `currencies` | currency-switcher |
| `currency_switcher` | currency-switcher |
| `product_filter` | product-filter |

## Shortcodes

| Shortcode | Plugin | Encloses | Output | Attributes | Description |
|---|---|---|---|---|---|
| `[products]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{"limit":{"type":"integer","minimum":1,"maximum":48,"default":4},"columns":{"type":"integer","minimum":1,"maximum":6,"default":4},"category":{"type":"string","maxLength":200},"tag":{"type":"string","maxLength":200},"ids":{"type":"string","maxLength":500},"orderby":{"type":"string","enum":["menu_order","popularity","rating","date","price","price-desc","rand"],"default":"menu_order"},"on_sale":{"type":"boolean"},"featured":{"type":"boolean"}}}` | A grid of products: [products limit="4" columns="4" category="slug" orderby="popularity" on_sale="1" featured="1" ids="1,2"] |
| `[shop_cart]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{}}` | The cart page: lines, quantities, totals, proceed to checkout. |
| `[woocommerce_cart]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{}}` | Alias of [shop_cart] for pages imported from WooCommerce. |
| `[shop_checkout]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{}}` | The checkout page: billing details, order review, payment methods, place order; also the order-received page (?order-received=ID&key=). |
| `[woocommerce_checkout]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{}}` | Alias of [shop_checkout] for pages imported from WooCommerce. |
| `[shop_my_account]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{}}` | My Account: login, dashboard, orders, view order, addresses, account details (?view=…). |
| `[woocommerce_my_account]` | shop | false | form | `{"type":"object","additionalProperties":false,"properties":{}}` | Alias of [shop_my_account] for pages imported from WooCommerce. |
| `[currency_switcher]` | currency-switcher | false | html | `{"type":"object","additionalProperties":false,"properties":{"view":{"type":"string","enum":["dropdown","links","flags"]},"flags":{"type":"boolean"}}}` | The currency switcher: [currency_switcher view="dropdown\|links\|flags"] |
| `[current_currency]` | currency-switcher | false | text | `{"type":"object","additionalProperties":false,"properties":{"format":{"type":"string","maxLength":40}}}` | The visitor's currency: [current_currency format="{flag} {code}"] ({flag} {code} {symbol} {description}) |
| `[product_filter]` | product-filter | false | form | `{"type":"object","additionalProperties":false,"properties":{"id":{"type":"integer","minimum":1},"autosubmit":{"type":"boolean"}},"required":["id"]}` | A product filter form: [product_filter id="1"] (build it in Products > Filters). Shown on archives of its content type. |

