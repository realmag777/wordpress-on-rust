# Site routes

Permalink structure: `/%postname%/`. Core prefixes: `/mcp`, `/uploads`, `/bs-assets`, `/theme-assets`, `/plugin-assets`, `/health`, `/feed`, `/robots.txt`, `/sitemap.xml`, `/api`.

WordPress-like resolution: front page, `/<page-path>/`, posts by the permalink structure, `/<type-slug>/` archives and `/<type-slug>/<slug>/` singles of content types with archives, `/category/<slug>/`, `/tag/<slug>/`, `/<taxonomy-slug>/<term>/`, `/author/<nicename>/`, `/YYYY/MM/` date archives, `?s=` search, `/page/N/` pagination, language prefix `/<lang>/` when several languages are enabled.

## Plugin routes

| Method | Path | Plugin | Capability |
|---|---|---|---|
| POST | `/shop/cart/add` | shop | public |
| POST | `/shop/cart/update` | shop | public |
| POST | `/shop/cart/undo` | shop | public |
| GET | `/shop/cart/fragment` | shop | public |
| POST | `/shop/checkout` | shop | public |
| POST | `/shop/order/verify-email` | shop | public |
| POST | `/shop/account/address` | shop | read |
| POST | `/shop/account/details` | shop | read |
| POST | `/shop/cart/coupon` | shop | public |
| POST | `/shop/cart/shipping` | shop | public |
| GET | `/shop/download/{token}` | shop | public |
| GET | `/shop/export/products.csv` | shop | edit_posts |
| POST | `/telegram-shop/webhook` | telegram-shop | public |
| GET | `/bulk-editor/export.csv` | bulk-editor | edit_posts |

