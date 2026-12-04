---
name: wprust-theme
description: Create or change a WP Rust theme — template hierarchy, template functions, assets, SEO requirements, child themes, the Rust part. Use for any front-end work.
---

# Writing a theme

A theme is `themes/<id>/` with `theme.json` (schema `schemas/theme.schema.json`), `templates/*.html`
(minijinja, autoescape on), `assets/` and optionally a Rust crate. Reference: `themes/news-basic`.

## Template hierarchy (like WordPress)

`front-page` → `home`/`index`; singular: `single-<type>-<slug>`, `single-<type>`, `single`; pages:
`page-<slug>`, `page`; archives: `archive-<type>`, `archive`; terms: `category-<slug>`, `category`,
`tag`, `taxonomy-<tax>`; `search`; `404`. Parts in `templates/parts/`, `{% include %}` / `{% extends "layout.html" %}`.

## Required (build fails without them, SEO law)

- `<html lang="{{ site().lang }}">` in the layout;
- `{{ head() }}` inside `<head>` — the core prints title, meta description, canonical, robots, hreflang,
  Open Graph, JSON-LD, preloads; never write these yourself;
- `{{ footer_scripts() }}` before `</body>`;
- images through `{{ thumbnail(post, "large", priority=true) }}` (srcset, sizes, width/height, lazy/eager);
- `{{ breadcrumbs() }}` where breadcrumbs are shown (JSON-LD follows automatically).

## Template functions

`head() footer() footer_scripts() body_class() site() option(group,key) query(spec) post(id)
meta(post,key) term() terms(post,tax) url(...) asset(path) thumbnail(...) menu(location)
widgets(area) breadcrumbs() pagination() money(m) price(post) user() t(text) shortcode(text)`.
Filters: `safe` (= sanitize, never raw), `sanitize`, `striptags`, `words(n)`, `date(fmt)`, `do_shortcode`.

## theme.json

Declares content types/meta the theme needs (e.g. `news`), `menus` locations, `widget_areas`,
`customizer` settings, `assets` (`css`, `js`, fonts — bundled by the asset pipeline with hashes),
`rust` part (`crate`, `template_functions`, `shortcodes` with attribute schemas), `parent` for child themes
(templates and assets override the parent's by file name).

## Rust part

Same rules as a plugin (`#![forbid(unsafe_code)]`, no fs/net/env, Host API only). Template functions
return JSON; shortcodes return text (escaped) or HTML (sanitized) as declared. Example:
`themes/news-basic/src/shortcodes.rs` (`[latest_posts type="news" count="5"]`).

## Checks

`wprust build` runs the theme SEO check, security checks of the Rust part and its tests.
`wprust seo-audit` crawls the site and reports `missing_title`, `missing_description`,
`missing_canonical`, `image_without_alt`, `image_without_size`, `lazy_main_image`, `heavy_page`,
`empty_link`, `broken`, `redirect_chain`, `unreachable`, `not_in_sitemap`. Look at the
page in a browser and compare with the design; check mobile width.
