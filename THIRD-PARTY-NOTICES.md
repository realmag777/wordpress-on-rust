# Third-party notices

The original code of WP Rust is under the MIT license (`LICENSE`). The files below come from other
projects and keep their own licenses. The texts of the GPL licenses are in `LICENSES/`.

## WordPress — GPL-2.0-or-later

Copyright 2011-2026 by the WordPress contributors. License: GNU GPL version 2 or later
(`LICENSES/GPL-2.0.txt`, `core/admin/assets/WORDPRESS-LICENSE.txt`).

- `core/admin/assets/wp-admin/`, `core/admin/assets/wp-includes/` and the other WordPress folders in
  `core/admin/assets/` — wp-admin CSS, JavaScript, Dashicons, TinyMCE and other libraries shipped
  with WordPress (each library keeps its own license as stated in its files).
- `core/admin/assets/wprust/editor-l10n.js`, `tinymce-i18n.js`, `media-templates.html`,
  `wplink-dialog.html` — captured from WordPress.
- `core/admin/templates/` — the markup of the admin screens reproduces wp-admin.
- `core/admin/help/` — WordPress admin help texts.
- `admin-skins/` — generated from the WordPress admin color schemes.

The `wprust` binary embeds `core/admin/` (templates, help and assets). A binary you distribute
therefore contains the GPL material listed above and must be distributed under the terms of the GPL.
To ship a binary under the MIT license only, replace these files with your own.

## Storefront and WooCommerce — GPL-3.0-or-later

Storefront theme by Automattic (WooCommerce), https://woocommerce.com/products/storefront/ — GNU GPL
version 3 or later (`LICENSES/GPL-3.0.txt`).

- `themes/husky-storefront/assets/css/storefront/` — Storefront CSS.
- `themes/husky-storefront/assets/fonts/WooCommerce.woff`, `WooCommerce.woff2`, `star.woff` — the WooCommerce icon and rating-star fonts.

## Fonts — SIL Open Font License 1.1

- Source Sans Pro, Nunito, Yesteryear (Google Fonts) in `themes/husky-storefront/assets/fonts/`.
- Font Awesome Free fonts (`fa-*.woff*`) in `themes/husky-storefront/assets/fonts/`
  (Font Awesome Free: fonts under SIL OFL 1.1, https://fontawesome.com/license/free).

## HUSKY demo theme

`themes/husky-storefront/assets/css/child.css`, `customstyle.css`, `bages.css`, `fontello.css` and the
`fontello` icon font come from the child theme of the HUSKY Products Filter demo site
(https://demo.products-filter.com) by the same author.

## Trademarks

WordPress® is a trademark of the WordPress Foundation; WooCommerce® is a trademark of Automattic.
WP Rust is not affiliated with or endorsed by them.
