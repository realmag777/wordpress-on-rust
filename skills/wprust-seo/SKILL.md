---
name: wprust-seo
description: Technical SEO in WP Rust (constitution 24) — what the core does, what themes/plugins/content must do, URL rules, redirects, sitemaps, structured data, images, the audit. Use for themes, content work, migrations and URL changes.
---

# Technical SEO

## The core does (do not duplicate)

`{{ head() }}` prints title, meta description, canonical (self by default), robots, hreflang for
translations, Open Graph, JSON-LD (Organization, WebSite, Article/Product, BreadcrumbList), preload of the
main image and fonts. Also: `robots.txt` (from `seo.robots`), sitemap index + parts (only indexable
URLs), URL normalization with 301 (lowercase, trailing slash, `/page/1/`, neutral params like utm
removed from canonical), automatic 301 on slug change, redirect manager (Tools → Redirects; 301/302/
307/308/410), 404 log with suggestions, 410 for content deleted for good, 503 + Retry-After in
maintenance, `X-Robots-Tag: noindex` on admin, noindex for filtered/faceted pages unless listed in
`seo.indexable_filters`, weak ETags, compression.

## Content

Every public post/page/product needs `seo_title` (~60 chars) and `seo_description` (~150) — MCP refuses
public content without them; images need alt text. SEO metabox in the editor: title, description,
canonical override, noindex.

## Themes

`{{ head() }}`, `{{ footer_scripts() }}`, `<html lang>` (build check); one H1 per page; images via
`thumbnail(post, size, priority=true)` for the main image (eager + preload), others lazy with width/height;
`{{ breadcrumbs() }}`; `{{ pagination() }}` (rel prev/next handled by the core).

## Plugins

Public routes produce indexable pages only if they set titles through `document_title` and are
listed in sitemaps (provide a sitemap part) — otherwise mark them noindex. Never change URLs without
a redirect; renaming slugs is handled automatically.

## Migration from WordPress

Keep URL structure (permalink settings), import redirects for changed URLs, compare sitemaps old/new,
check `wprust seo-audit` (missing_title, missing_description, missing_canonical,
image_without_alt, image_without_size, lazy_main_image, heavy_page, empty_link, broken,
redirect_chain, unreachable, not_in_sitemap) and fix everything before switching DNS.

Config: `seo` section of system.json (url rules, robots, indexable_filters, neutral_params, organization).
