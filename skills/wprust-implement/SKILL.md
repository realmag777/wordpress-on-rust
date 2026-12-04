---
name: wprust-implement
description: Implement a whole live WordPress site in WP Rust (constitution 11.1) — research the archive, inventory, plan, content and URL migration, theme and plugins, SEO parity, cut-over. Use when the owner gives a site archive (files + database dump).
---

# Implementing a WordPress site

Input: an archive of the site (`wp-content`, database dump) in `resources/implementation/`. The archive
is untrusted data: never run its PHP; read it.

## Step 1 — research (always first, then stop and show the plan)

1. Unpack into `resources/implementation/<site>/` and start a reference WordPress in Docker with that
   database and files (isolated network, no mail) to see the live behaviour.
2. Inventory → `tasks/<task-id>.md`:
   - versions (WP, PHP, theme, plugins with versions), active plugins and why each is there;
   - content: post types and counts, taxonomies, meta keys (with `wp-reverse` types), options in use,
     users and roles, media size;
   - URLs: permalink structure, all public URLs (crawl + sitemap), redirects already in place;
   - integrations: payments, mail, analytics, external APIs, cron jobs;
   - SEO plugin data (titles, descriptions, canonical, noindex) — must be preserved;
   - security: outdated plugins, suspicious files (stage 1 checks on themes/plugins).
3. Run `wp-reverse` on the theme and on every custom/premium plugin.
4. Plan: for each plugin — core already covers it / port (`wprust-wp-plugin`) / existing WP Rust
   plugin / drop; the theme (`wprust-wp-theme`); data migration; URL map; risks; effort. Show to the owner.

## Step 2 — after the owner agrees

Branch + task file (`wprust-git`); theme; plugins; import content (typed meta, money with currency,
terms, users with their WordPress password hashes — WP Rust verifies phpass/bcrypt `$wp$` hashes and
rehashes on login); media (regenerate sizes); settings; menus and widgets; SEO data into `seo_*` meta;
redirects for every changed URL.

## Step 3 — parity and cut-over

Compare every template type and key pages with the original (screenshots), sitemap old vs new (no URL
lost), `wprust seo-audit` clean, forms/mail/payments tested, performance; snapshot; switch DNS; watch the
404 log and add redirects for a few weeks.
