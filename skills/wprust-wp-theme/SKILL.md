---
name: wprust-wp-theme
description: Port a WordPress theme from a zip to a WP Rust theme (constitution 11) — wp-reverse map, template hierarchy mapping, PHP template tags to template functions, assets, menus, widgets, customizer, SEO requirements, visual comparison.
---

# Porting a WordPress theme

1. **Map** with `wp-reverse` (templates, hooks, customizer settings, menus, sidebars, enqueued assets,
   shortcodes, post types the theme registers). Install the theme in the reference WordPress and take
   screenshots of every template type (front, archive, single, page, search, 404) at desktop and mobile.
2. **Theme skeleton** `themes/<id>/theme.json`: menus locations (`register_nav_menus`), widget areas
   (`register_sidebar`), customizer settings (`add_setting` → typed `customizer` settings), assets.
3. **Templates**: same file names as the WordPress hierarchy (`single.php` → `single.html` …);
   `get_header/get_footer/get_template_part` → `{% extends %}` / `{% include %}`; The Loop → `{% for post in posts %}`;
   template tags → template functions:

   | WordPress | WP Rust |
   |---|---|
   | `wp_head()` / `wp_footer()` | `{{ head() }}` / `{{ footer_scripts() }}` (required) |
   | `the_title()`, `the_content()`, `the_excerpt()` | `{{ post.title }}`, `{{ post.content \| safe }}`, `{{ post.excerpt \| safe }}` |
   | `the_permalink()`, `home_url()` | `{{ post.url }}`, `{{ site().url }}` |
   | `the_post_thumbnail()` | `{{ thumbnail(post, "large") }}` |
   | `wp_nav_menu()` | `{{ menu("primary") }}` |
   | `dynamic_sidebar()` | `{{ widgets("sidebar-1") }}` |
   | `get_option()` / `get_theme_mod()` | `option(group, key)` |
   | `WP_Query` | `query({...})` |
   | `the_posts_pagination()` | `{{ pagination() }}` |
   | `body_class()` | `{{ body_class() }}` |
   | `__()` / `_e()` | `{{ t("...") }}` |
4. **PHP logic** in `functions.php`: presentational helpers → template functions in the theme's Rust part;
   features (post types, shortcodes with data, forms) → a plugin, not the theme.
5. **Assets**: copy CSS/JS/fonts, declare them; drop jQuery dependencies where possible; no third-party
   scripts without the owner's consent (CSP).
6. **Compare**: screenshots side by side with the WordPress original; `wprust seo-audit`; mobile width.

Reference theme: `themes/news-basic`.
