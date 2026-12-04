#!/bin/sh
# Copies the WordPress admin assets used by the WP Rust admin (GPL-2.0-or-later)
# from resources/wordpress into core/admin/assets, keeping the WordPress layout so
# relative URLs inside the CSS keep working. Re-run after updating the donor.
set -e
SRC="${1:-resources/wordpress}"
DST="core/admin/assets"
rm -rf "$DST/wp-admin" "$DST/wp-includes"
mkdir -p "$DST/wp-admin" "$DST/wp-includes/js" "$DST/wp-includes/css" "$DST/wp-includes/js/dist"
cp -r "$SRC/wp-admin/css" "$SRC/wp-admin/images" "$SRC/wp-admin/js" "$DST/wp-admin/"
cp -r "$SRC/wp-includes/fonts" "$SRC/wp-includes/images" "$DST/wp-includes/"
for f in dashicons buttons editor media-views admin-bar jquery-ui-dialog wp-auth-check wp-pointer wp-tooltip; do
  for v in "" ".min" "-rtl" "-rtl.min"; do
    [ -f "$SRC/wp-includes/css/$f$v.css" ] && cp "$SRC/wp-includes/css/$f$v.css" "$DST/wp-includes/css/"
  done
done
for d in jquery tinymce plupload imgareaselect thickbox jcrop; do
  [ -d "$SRC/wp-includes/js/$d" ] && cp -r "$SRC/wp-includes/js/$d" "$DST/wp-includes/js/"
done
for f in "$SRC"/wp-includes/js/*.js; do cp "$f" "$DST/wp-includes/js/"; done
for f in i18n hooks dom-ready a11y url escape-html; do
  for v in ".js" ".min.js"; do
    [ -f "$SRC/wp-includes/js/dist/$f$v" ] && cp "$SRC/wp-includes/js/dist/$f$v" "$DST/wp-includes/js/dist/"
  done
done
mkdir -p "$DST/wp-includes/css/dist/base-styles"
cp "$SRC"/wp-includes/css/dist/base-styles/* "$DST/wp-includes/css/dist/base-styles/"
cp "$SRC/license.txt" "$DST/WORDPRESS-LICENSE.txt"
grep "wp_version =" "$SRC/wp-includes/version.php" > "$DST/WORDPRESS-VERSION.txt"
du -sh "$DST"
