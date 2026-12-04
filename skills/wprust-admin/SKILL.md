---
name: wprust-admin
description: Add things to the WP Rust admin in the WordPress style — plugin admin pages, settings pages, typed fields in the editor, dashboard widgets, menu items; what exists in the draft and what does not.
---

# Admin extensions

The admin reproduces wp-admin 1:1 (WordPress CSS/JS, list tables, classic editor with TinyMCE and the
media modal, admin color schemes from `admin-skins/`). URLs: `/<admin_path>/<screen>` without `.php`.

## What a plugin can add (draft)

| Need | How |
|---|---|
| Settings screen | `settings` + `settings_page` (sections with fields `group.key`, controls text/textarea/checkbox/select/password/number/url/email; `secret: true` keeps values hidden and unchanged when left empty). Menu under the given `parent` (e.g. `options-general`). |
| Own screen | `admin_pages` + `r.admin_page(...)`: the plugin returns inner HTML, a redirect or a notice. HTML is sanitized (forms allowed, scripts and handlers removed); forms must post `_wpnonce` = `req.nonce`; input validated by the page's `input` schema. Parent can be a core menu (`tools`, `options-general`) or a content type list (`edit?post_type=<type>`). |
| Fields in the editor | typed `meta_fields` of a content type appear in the "Fields" box with the right control (money, bool, date, json…); SEO box for public types. |
| A content type menu | `content_types` with `menu_icon` (dashicons) and `menu_position`; taxonomies with `show_admin_column`. |
| Dashboard widget | filter `admin_dashboard_widgets` returning `[{title, html}]` (sanitized). |

Not in the draft: custom list-table columns, custom metabox code, admin JS from plugins, screen
options per plugin. Use an admin page for anything else.

## Style rules

Use WordPress markup and classes (`wrap`, `wp-heading-inline`, `form-table`, `widefat striped`,
`button button-primary`, `notice notice-success`), translations through the plugin text domain, no
inline scripts. Check the screen next to the same WordPress screen (reference WP in Docker) at desktop and
mobile width; no console errors.
