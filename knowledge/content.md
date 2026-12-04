# Content

## Content types

| Type | Label | Owner | Hierarchical | Archive | Slug | Supports | Taxonomies |
|---|---|---|---|---|---|---|---|
| `attachment` | Media | core | false | false |  | title, author |  |
| `customer_order` | Customer orders | my-orders | false | true | customer_order | title |  |
| `news` | News | theme:husky-storefront | false | true | news | title, editor, excerpt, thumbnail, author, revisions | category, post_tag |
| `page` | Pages | core | true | false |  | title, editor, thumbnail, author, page-attributes, revisions, comments, custom-fields |  |
| `post` | Posts | core | false | false |  | title, editor, excerpt, thumbnail, author, revisions, comments, custom-fields | category, post_tag |
| `product` | Products | shop | false | true | product | title, editor, excerpt, thumbnail, revisions, comments, custom-fields | product_cat, product_tag, product_brand, product_shipping_class, locations, pa_collection, pa_color, pa_season, pa_size, pa_tissue_density_range |
| `product_variation` | Variations | shop | false | false | product_variation | title | pa_collection, pa_color, pa_season, pa_size, pa_tissue_density_range |
| `shop_coupon` | Coupons | shop | false | false | shop_coupon | title, excerpt |  |
| `shop_order` | Orders | shop | false | false | shop_order | title |  |

## Taxonomies

| Taxonomy | Label | Hierarchical | Object types | Owner |
|---|---|---|---|---|
| `category` | Categories | true | post, news | core |
| `locations` | Locations | true | product | site |
| `pa_collection` | Collection | false | product, product_variation | shop |
| `pa_color` | Color | false | product, product_variation | shop |
| `pa_season` | Season | false | product, product_variation | shop |
| `pa_size` | Size | false | product, product_variation | shop |
| `pa_tissue_density_range` | Tissue density range | false | product, product_variation | shop |
| `post_tag` | Tags | false | post, news | core |
| `product_brand` | Brands | true | product | shop |
| `product_cat` | Categories | true | product | shop |
| `product_shipping_class` | Shipping classes | false | product | shop |
| `product_tag` | Tags | false | product | shop |

## Meta fields (typed)

| Object | Key | Type | Indexed | Translatable | Multiple |
|---|---|---|---|---|---|
| attachment | `alt` | string | true | false | false |
| attachment | `attached_file` | string | true | false | false |
| attachment | `attachment_metadata` | json | true | false | false |
| comment | `rating` | int | true | false | false |
| comment | `verified` | bool | false | false | false |
| customer_order | `owner_id` | int | true | false | false |
| customer_order | `product_id` | int | false | false | false |
| customer_order | `qty` | int | false | false | false |
| customer_order | `total` | money | false | false | false |
| news | `breaking` | bool | true | false | false |
| news | `source_url` | string | false | false | false |
| post | `seo_canonical` | string | false | false | false |
| post | `seo_description` | string | false | true | false |
| post | `seo_noindex` | bool | true | false | false |
| post | `seo_og_image` | int | false | false | false |
| post | `seo_title` | string | false | true | false |
| post | `thumbnail_id` | int | true | false | false |
| product | `active_price` | money | true | false | false |
| product | `attributes` | json | false | false | false |
| product | `average_rating` | decimal | true | false | false |
| product | `backorders` | string | false | false | false |
| product | `button_text` | string | false | false | false |
| product | `catalog_visibility` | string | true | false | false |
| product | `children` | json | false | false | false |
| product | `cross_sell_ids` | json | false | false | false |
| product | `default_attributes` | json | false | false | false |
| product | `download_expiry` | int | false | false | false |
| product | `download_limit` | int | false | false | false |
| product | `downloadable` | bool | false | false | false |
| product | `downloads` | json | false | false | false |
| product | `featured` | bool | true | false | false |
| product | `fixed_prices` | json | false | false | false |
| product | `gallery` | json | false | false | false |
| product | `height` | decimal | false | false | false |
| product | `length` | decimal | false | false | false |
| product | `manage_stock` | bool | false | false | false |
| product | `max_price` | money | false | false | false |
| product | `min_price` | money | true | false | false |
| product | `on_sale` | bool | true | false | false |
| product | `price` | money | false | false | false |
| product | `price_range_ids` | json | false | false | false |
| product | `product_type` | string | true | false | false |
| product | `product_url` | string | false | false | false |
| product | `review_count` | int | false | false | false |
| product | `reviews_allowed` | bool | false | false | false |
| product | `sale_from` | datetime | false | false | false |
| product | `sale_price` | money | false | false | false |
| product | `sale_to` | datetime | false | false | false |
| product | `sku` | string | true | false | false |
| product | `sold_individually` | bool | false | false | false |
| product | `stock` | int | true | false | false |
| product | `stock_status` | string | true | false | false |
| product | `tax_class` | string | false | false | false |
| product | `tax_status` | string | false | false | false |
| product | `total_sales` | int | true | false | false |
| product | `upsell_ids` | json | false | false | false |
| product | `virtual` | bool | false | false | false |
| product | `weight` | decimal | true | false | false |
| product | `width` | decimal | false | false | false |
| product_variation | `active_price` | money | true | false | false |
| product_variation | `backorders` | string | false | false | false |
| product_variation | `download_expiry` | int | false | false | false |
| product_variation | `download_limit` | int | false | false | false |
| product_variation | `downloadable` | bool | false | false | false |
| product_variation | `downloads` | json | false | false | false |
| product_variation | `fixed_prices` | json | false | false | false |
| product_variation | `height` | decimal | false | false | false |
| product_variation | `length` | decimal | false | false | false |
| product_variation | `manage_stock` | bool | false | false | false |
| product_variation | `on_sale` | bool | false | false | false |
| product_variation | `price` | money | false | false | false |
| product_variation | `sale_from` | datetime | false | false | false |
| product_variation | `sale_price` | money | false | false | false |
| product_variation | `sale_to` | datetime | false | false | false |
| product_variation | `sku` | string | true | false | false |
| product_variation | `stock` | int | false | false | false |
| product_variation | `stock_status` | string | false | false | false |
| product_variation | `tax_class` | string | false | false | false |
| product_variation | `variation_attributes` | json | false | false | false |
| product_variation | `variation_description` | string | false | false | false |
| product_variation | `virtual` | bool | false | false | false |
| product_variation | `weight` | decimal | false | false | false |
| product_variation | `width` | decimal | false | false | false |
| shop_coupon | `amount` | string | false | false | false |
| shop_coupon | `date_expires` | datetime | true | false | false |
| shop_coupon | `discount_type` | string | false | false | false |
| shop_coupon | `email_restrictions` | json | false | false | false |
| shop_coupon | `exclude_sale_items` | bool | false | false | false |
| shop_coupon | `excluded_product_categories` | json | false | false | false |
| shop_coupon | `excluded_product_ids` | json | false | false | false |
| shop_coupon | `free_shipping` | bool | false | false | false |
| shop_coupon | `individual_use` | bool | false | false | false |
| shop_coupon | `limit_usage_to_x_items` | int | false | false | false |
| shop_coupon | `maximum_amount` | string | false | false | false |
| shop_coupon | `minimum_amount` | string | false | false | false |
| shop_coupon | `product_categories` | json | false | false | false |
| shop_coupon | `product_ids` | json | false | false | false |
| shop_coupon | `usage_count` | int | true | false | false |
| shop_coupon | `usage_limit` | int | false | false | false |
| shop_coupon | `usage_limit_per_user` | int | false | false | false |
| shop_order | `anonymized` | bool | true | false | false |
| shop_order | `base_currency` | string | false | false | false |
| shop_order | `billing` | json | false | false | false |
| shop_order | `billing_email` | string | true | false | false |
| shop_order | `billing_name` | string | true | false | false |
| shop_order | `cart_tax` | money | false | false | false |
| shop_order | `created_via` | string | false | false | false |
| shop_order | `currency` | string | false | false | false |
| shop_order | `customer_comments` | string | false | false | false |
| shop_order | `customer_id` | int | true | false | false |
| shop_order | `customer_name` | string | false | false | false |
| shop_order | `customer_note` | string | false | false | false |
| shop_order | `customer_phone` | string | false | false | false |
| shop_order | `date_completed` | datetime | true | false | false |
| shop_order | `date_paid` | datetime | true | false | false |
| shop_order | `discount_total` | money | false | false | false |
| shop_order | `download_permissions_granted` | bool | false | false | false |
| shop_order | `new_order_email_sent` | bool | false | false | false |
| shop_order | `order_items` | json | false | false | false |
| shop_order | `order_key` | string | true | false | false |
| shop_order | `order_status` | string | true | false | false |
| shop_order | `order_total` | money | false | false | false |
| shop_order | `payment_method` | string | false | false | false |
| shop_order | `payment_method_title` | string | false | false | false |
| shop_order | `prices_include_tax` | bool | false | false | false |
| shop_order | `recorded_coupon_usage` | bool | false | false | false |
| shop_order | `recorded_sales` | bool | false | false | false |
| shop_order | `refunded_total` | money | false | false | false |
| shop_order | `shipping` | json | false | false | false |
| shop_order | `shipping_address` | string | false | false | false |
| shop_order | `shipping_tax` | money | false | false | false |
| shop_order | `shipping_total` | money | false | false | false |
| shop_order | `stock_reduced` | bool | false | false | false |
| shop_order | `subtotal` | money | false | false | false |
| shop_order | `telegram_chat_id` | int | true | false | false |
| shop_order | `total_tax` | money | false | false | false |
| shop_order | `transaction_id` | string | true | false | false |
| shop_order | `visitor` | string | false | false | false |
| term | `pf_color` | string | false | false | false |
| term | `pf_image` | int | false | false | false |
| term | `pf_image_url` | string | false | false | false |
| term | `pf_order` | int | false | false | false |
| term | `seo_canonical` | string | false | false | false |
| term | `seo_description` | string | false | true | false |
| term | `seo_noindex` | bool | true | false | false |
| term | `seo_og_image` | int | false | false | false |
| term | `seo_title` | string | false | true | false |
| user | `billing` | json | false | false | false |
| user | `description` | string | true | false | false |
| user | `first_name` | string | true | false | false |
| user | `last_name` | string | true | false | false |
| user | `nickname` | string | true | false | false |
| user | `shipping` | json | false | false | false |

