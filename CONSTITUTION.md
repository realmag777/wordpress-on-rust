# WP Rust: Constitution and Technical Specification (a CMS in Rust)

## 0. Status of this document

This is a working version, not a final one. The decisions in it may change during the build: the project owner will look at the draft version of the system and edit the document as the work goes on. If, during implementation, it turns out that some decision here works badly, the agent does what it reasonably judges best and says so in its report.

The document is at once:
- the **constitution** of the system: the laws that every agent working with a WP Rust site knows;
- the **specification** for the first draft version (section 17).

The system is called **WP Rust** (section 16). The core binary is called `wprust`, and the root installation folder is `site/`.

---

## 1. Essence

WP Rust is a CMS run by AI. It is a system for sites of any kind (blog, news site, catalog, store, portal, Telegram store), written in Rust. In appearance and in concepts it follows WordPress: the same admin panel, the same classic editor, the same concepts of themes, plugins, content types, taxonomies, meta and settings. A person who knows WordPress should not be able to tell whether they launched WordPress or WP Rust (apart from the logo). Inside, it is a new system without the WordPress leftovers.

The system is built and maintained by an AI agent. Any agent (Claude, DeepSeek in Telegram, anything else) connected to the site reads `system.json`, learns from it about the constitution and the skills folder, and with that knowledge can immediately make themes, plugins and pages for a person, and port ideas over from WordPress. The person talks to the agent and does not write code by hand. You can reach into the JSON files and CSS by hand, but then there is no guarantee that it works.

WordPress serves as a donor: its concepts, interface, plugin ideas and themes are ported by the agent following skills, and whatever is unnecessary is thrown away.

The project is open source: its own code is under the MIT license, and the parts carried over from WordPress keep their GPL license (law 12, section 16).

---

## 2. Laws of the system

1. **The backend is Rust only.** There are no other languages on the server. In the browser, themes, the admin panel and page builders use HTML, CSS and JavaScript.
2. **`system.json` is the single source of truth about what the system consists of.** What is not listed in `system.json` does not exist in the system. At startup the core reads it and looks for nothing else.
3. **The load order is decided at build time and recorded in `system.json`.** The agent determines the plugin order during the build and writes it into `system.json`. At startup the loader checks that this order is consistent with the dependencies and the pipeline stages. A contradiction or conflict means the system does not start and prints a clear error. At runtime the order does not change and nobody "guesses" it.
4. **Each plugin does only what it has declared.** A plugin declares in advance its roles, hooks, stages, dependencies and MCP tools. The core will not let it register anything undeclared.
5. **Money never travels as a bare number.** Any amount is a "sum + currency" pair (the `Money` type), with arithmetic free of floats. Comparing amounts in different currencies without an explicit conversion is forbidden at the type level.
6. **Meta is typed.** Every field has a type, and the value is stored in a column of its own type (section 7.6). A number is stored as a number, a date as a date.
7. **A plugin is not connected without tests.** The agent does not enable a plugin in `system.json` unless its tests and the core contract tests have passed. This replaces the human programmer as a safeguard against errors.
8. **Updates are automatic by default and require no action from the owner.** The agent rebuilds, tests and restarts, and rolls back on failure. The owner can turn off auto-update or choose a different update provider in `system.json` (section 14).
9. **Background work runs only on a real scheduler.** No pseudo-crons triggered by a visitor's arrival. Tasks are run by the core scheduler on a schedule, regardless of visits.
10. **The database is not littered.** Everything that accumulates (temporary data, logs, history) has a lifetime, and the system cleaner deletes what has expired. The lifetimes are set in `system.json`.
11. **Backward compatibility with WordPress is not a goal.** PHP is not executed. Compatibility is conceptual and visual.
12. **The license is MIT, with the GPL parts marked.** The project's own code is under the MIT license. The admin panel and the editor carry over WordPress CSS, markup, scripts and help texts (GPL v2+), and a theme may reuse GPL theme CSS; these files keep their GPL license and are listed in `THIRD-PARTY-NOTICES.md`. The `wprust` binary embeds the admin files, so a distributed binary contains GPL material.
13. **The core is the only gateway.** A plugin or a theme may be badly written, but that does not make the backend leaky: login, permissions, CSRF, SQL, output, files, network and processes are controlled by the core, and whole classes of vulnerabilities are impossible by construction (section 18).
14. **The agent works through git.** Any agent that changes anything in the system (code, themes, plugins, JSON, bulk content edits, implementation) keeps the task plan in `tasks/<task-id>.md`, commits every finished step, marks working versions with tags, makes alternatives in branches, and rolls back to a commit or a tag rather than by hand. Site data (the database, uploads) does not live in git: before actions that change data, the core takes a database snapshot (section 19).
15. **Knowledge about the site is generated, not written by hand.** The `knowledge/` library is assembled by the core from what is actually registered, on every build and with the `wprust knowledge` command, so it does not go stale (section 20).
16. **Technical SEO is guaranteed by the core.** Whatever theme or plugin is written, the site's technical SEO stays at a high level: the core owns `<head>`, the sitemap, robots, canonicals, response codes and structured data; plugins only add to them and cannot break what the core guarantees (section 24).
17. **An instance does only what it is assigned.** The instance roles (`front`, `admin`, `api`, `mcp`) are recorded in `system.json`; the routes of a role that is not assigned physically do not exist. The admin panel lives at a non-obvious path, and the management API listens only on localhost and requires a key (section 25).
18. **Plugins and themes come only from verified sources, and the system repairs itself.** Nothing is installed from binaries; the sources a plugin was built from are kept in the system with their history; installation and updates go through a verification pipeline; vulnerabilities that are found are closed by the maintenance agent without the author's involvement (section 26).

---

## 3. Glossary

- **Core** — the `wprust` binary: loader, routing, users, data, meta, queries, languages, currencies, media, scheduler, MCP server, admin panel.
- **Plugin** — an extension of the system in Rust, as in WordPress. The word "module" is not used; it is "plugin" everywhere.
- **Plugin role** — a contract (a Rust trait) that the core knows and can call: a price stage, an admin page, a content type, a template function, an MCP tool, a page builder, and so on. Not to be confused with user roles.
- **User role** — a set of user permissions (administrator, editor, customer...), as in WordPress.
- **Hook** — an action or a filter, as in WordPress, but typed.
- **Pipeline and stage** — a fixed sequence of stages (for example, price calculation); a plugin declares which stage it works at.
- **Theme** — a folder with templates, CSS, JS and, if needed, its own part in Rust (section 8).
- **Data provider** — a storage driver (MariaDB, PostgreSQL, SQLite, an external API...). The mechanism is in the core; the providers themselves are in the `providers/` folder.
- **Skill** — an instruction for the agent (`SKILL.md`) on how to do a particular kind of work in WP Rust.
- **MCP channel** — the agent's access point to the site through MCP with a defined level of permissions (section 7.14).

---

## 4. Folder structure

```
site/
  system.json              # the single source of truth: composition, order, settings
  CONSTITUTION.md          # this document (laws and concepts), referenced from system.json
  wprust                # core binary
  build.lock               # build fingerprint: toolchain, core version, plugin hashes
  plugins/
    <plugin-id>/
      plugin.json          # plugin descriptor (roles, hooks, stages, deps, mcp tools)
      PLUGIN.md            # plugin concept in plain language (for agents deriving new plugins)
      src/                 # Rust sources
      tests/
  providers/
    <provider-id>/         # data providers: mariadb, postgres, sqlite, external sources
      provider.json
      src/
  themes/
    <theme-id>/
      theme.json
      templates/           # template hierarchy: header, footer, single, archive...
      assets/              # css, js, images
      src/                 # optional Rust part of the theme (see section 8)
  admin-skins/
    <skin-id>/
      skin.json
      skin.css
  skills/
    <skill-id>/
      SKILL.md
  knowledge/               # generated by the core: what this site is made of (section 20)
  tasks/                   # agent task plans, one file per task (law 14)
  snapshots/               # database snapshots before data-changing actions (section 19)
  languages/               # .po / .mo files, same as WordPress
  uploads/
    2026/
      10/                  # year/month hierarchy, same as WordPress
  resources/               # donor material: WordPress sources, Node.js bot engine, zips
  logs/
```

---

## 5. `system.json`

The agent writes the schema as a JSON Schema, and the core validates the file at startup. Example:

```json
{
  "wprust": { "version": "0.1.0", "toolchain": "1.xx.x" },

  "constitution": "CONSTITUTION.md",
  "skills_dir": "skills/",
  "knowledge_dir": "knowledge/",

  "site": {
    "url": "https://example.com",
    "languages": ["en"],
    "default_language": "en"
  },

  "currencies": {
    "base": "EUR",
    "list": ["EUR"]
  },

  "data": {
    "default_provider": "mariadb",
    "providers": {
      "mariadb": { "dsn_env": "DB_DSN" }
    }
  },

  "theme": "news-basic",
  "admin_skin": "default",

  "plugins": [
    { "id": "seo-basic", "source": { "type": "local" }, "version": "0.1.0", "enabled": true, "order": 10 },
    { "id": "tg-shop", "source": { "type": "git", "url": "https://github.com/...", "rev": "v0.1.0" }, "version": "0.1.0", "enabled": true, "order": 20 }
  ],

  "media": {
    "max_upload_mb": 20,
    "allowed_types": ["image/jpeg", "image/png", "image/webp", "image/avif", "application/pdf"],
    "image_sizes": { "thumbnail": [150, 150, true], "medium": [300, 300, false], "large": [1024, 1024, false] },
    "convert_to": "webp"
  },

  "cron": {
    "timezone": "Europe/Madrid"
  },

  "cleanup": {
    "transients_max_idle_days": 7,
    "cleaner_schedule": "0 3 */3 * *",
    "logs_keep_days": 30,
    "revisions_keep": 5
  },

  "updates": {
    "auto": true,
    "channel": "stable",
    "source": "https://updates.wprust.example"
  },

  "mcp": {
    "endpoint": "/mcp",
    "public_channels": {
      "catalog": { "open": true, "tools": ["catalog.search", "catalog.filter", "catalog.product"] }
    },
    "executor_profiles": {
      "content-writer": { "tools": ["content.*", "media.upload"], "max_ttl_hours": 72 },
      "support-bot": { "tools": ["orders.read", "catalog.*"], "max_ttl_hours": 720 }
    }
  }
}
```

Plugin sources (`source.type`): `local` (lives in `plugins/`, written by the agent for this site), `git` (any git repository), `marketplace` (reserved for the future).

Secrets (keys, passwords, DSNs) are not written into `system.json`, only references to environment variables. MCP keys are stored in the database as hashes.

---

## 6. `plugin.json`

```json
{
  "id": "currency-rates",
  "name": "Currency rates",
  "version": "0.1.0",
  "wprust": ">=0.1.0 <0.2.0",
  "requires": [],
  "roles": ["price_stage", "admin_page", "cron_job", "mcp_tools"],
  "stages": [ { "pipeline": "price", "stage": "currency_conversion" } ],
  "hooks": { "actions": ["order_created"], "filters": ["product_price_display"] },
  "meta_fields": [
    { "object": "product", "key": "cost_price", "type": "money", "indexed": true }
  ],
  "cron": [ { "id": "refresh_rates", "schedule": "0 */6 * * *" } ],
  "mcp_tools": [ { "name": "currency.set_rate", "scope": "admin" } ],
  "retention": { "currency_rates_history": "90d" }
}
```

The loader checks `plugin.json` against what the plugin actually registers. A mismatch means the plugin is not loaded.

---

## 7. The core

### 7.1 Loader
- Reads and validates `system.json`, checks `build.lock` (compiler version, core version, plugin hashes). A mismatch means startup is refused with the message "rebuild".
- Takes the plugin order from `system.json` and checks that it is consistent with the dependencies and stages (law 3).
- Loads the plugins, calls their registration, and checks it against `plugin.json`.
- Modes: `production` (starts once, everything in memory) and `dev` (templates and CSS are picked up on the fly).

### 7.2 Routing
- Routes are registered by the core, plugins, content types and the theme.
- Permalinks work as in WordPress, with a language prefix when there are several languages.
- Route conflicts are detected at startup.

### 7.3 Users, user roles, login
- Users, sessions, login, logout, password recovery. Passwords use argon2.
- User roles and capabilities follow the WordPress model. What each role can do is described in JSON (`roles` in `system.json` or a separate `roles.json`, the agent decides). It is configured by the agent or by hand. Plugins add their own capabilities.
- The login, registration and password recovery pages are carried over from WordPress one to one, with only the WP Rust logo instead of the WordPress logo.

### 7.4 Hooks and pipelines
- Typed actions and filters.
- Pipelines with fixed stages. The core's base pipelines:
  - `price`: `base` → `rules` (discounts, "buy 2 get 3") → `currency_conversion` → `rounding` → `tax` → `display`;
  - `request`: `auth` → `route` → `handler` → `render`;
  - `content_save`: `validate` → `sanitize` → `store` → `after_store`.
- Plugins can add their own pipelines and stages, but cannot change the order of the core's stages.
- Thresholds in discount rules are set in the base currency or with an explicit currency; conversion happens only at the `currency_conversion` stage.

### 7.5 Data and providers
- The data provider mechanism is built into the core. The providers themselves live in `providers/`.
- Bundled: MariaDB/MySQL and SQLite in the first version, PostgreSQL to follow.
- A site can keep different data in different storages and formats: each content type or plugin can have its own provider, with `default_provider` as the default. This lays the groundwork for synchronization, external sources and admin extensions.
- Schema migrations are applied automatically during the build.

### 7.6 Content types, taxonomies, typed meta
- Content types (like custom post types): post, page, news item, product, car, event... They are declared by a plugin or a theme.
- Taxonomies, hierarchical and flat, as in WordPress.
- **Meta as in WordPress, but typed.** The meta table follows the model of `wp_postmeta`, but instead of a single text value column it has several columns by type:

```
meta
  id
  object_type      -- post, term, user, ...
  object_id
  meta_key
  value_type       -- string | int | decimal | bool | datetime | json | money
  lang             -- NULL for non-translatable values, language code otherwise
  v_string         TEXT
  v_int            BIGINT
  v_decimal        DECIMAL(30,10)
  v_bool           BOOLEAN
  v_datetime       DATETIME
  v_json           JSON
  v_currency       CHAR(3)          -- used together with v_decimal for money
```

  - The field type is declared in `plugin.json` or in the theme (`meta_fields`). The value is written to the column of its own type, and the rest are NULL.
  - Indexes on the pairs `(meta_key, v_int)`, `(meta_key, v_decimal)`, `(meta_key, v_datetime)`, `(meta_key, v_string(prefix))`. Numbers are compared and sorted as numbers, dates as dates, booleans as booleans.
  - Translatable fields store one row per language (`lang`).
  - The agent may refine the exact schema (columns, indexes), as long as it keeps the principle of "a column of its own for each type".

### 7.7 Queries and filtering
- The core provides a query engine: selection by content type with filters on meta and taxonomies, sorting, pagination, and counting by filter option (facets).
- The same engine is used by theme templates (section 8.3), the admin panel, MCP channels and filter plugins. Plugins do not write their own SQL for typical selections.

### 7.8 Languages
- Interface translation works as in WordPress: `.po` / `.mo` files in the `languages/` folder, the same text domains. The difference: the files are read once at startup and live in memory.
- The site languages are in `system.json`. Translatable content fields work through `lang` in meta and in the main post fields.
- Language URLs and hreflang when there are several languages.

### 7.9 Currencies
- By default a site has one currency. While there is only one, there is no currency management interface.
- When a second currency is added, a currency management page appears in the admin panel, modeled on the WOOCS plugin (FOX Currency Switcher): a list of currencies, the rate against the base currency, a manual rate or automatic updates from a rate source, the symbol, the symbol position, the number of decimals, rounding, and the default currency for geolocation.
- The `Money` type and the `currency_conversion` stage in the price pipeline are always present.

### 7.10 Media
- Uploads go to `uploads/YYYY/MM/`, as in WordPress.
- Restrictions (size, file types), image sizes and format conversion are set in `system.json` (section 5).

### 7.11 Settings
- A settings store with types and groups; the settings pages are built from the declaration.
- No "autoload everything": setting groups are loaded into memory at startup if they are needed, and updated when they change.

### 7.12 Scheduler (a real cron)
- The scheduler is written in Rust and lives inside the core; it runs in the background continuously, regardless of visitors.
- Tasks are registered by the core and plugins (`cron` in `plugin.json`), with the schedule in cron format.
- Retries on failure, an execution log, and the task list and history are visible in the admin panel.

### 7.13 Temporary data (transients) and the cleaner
- Temporary data is needed, but only for what is truly one-off: the cache of an external API response, an intermediate result of a long operation, a token for a limited time.
- Every record has a mandatory lifetime. They are stored separately from settings.
- The system cleaner runs on the schedule from `system.json` (`cleanup.cleaner_schedule`) and deletes expired records and those not updated for longer than `cleanup.transients_max_idle_days`. The same cleaner watches logs and revisions according to their own lifetimes.

### 7.14 MCP server
The MCP server is built into the core. Agents manage the site through it. Access is divided into levels:

- **Administrator (one).** The main channel with full permissions. A site always has exactly one active administrator key; there cannot be two administrators. The key is created at installation (`wprust mcp admin-key`, shown once, with only the hash stored in the database). Issuing a new administrator key revokes the old one. Connecting the administrator is the first thing done on a new site.
- **Executors (any number).** Through MCP, the administrator issues temporary keys for other agents and services. Each key is tied to a permission profile (`executor_profiles` in `system.json`: which tools are allowed), has an expiry, and can be revoked at any moment. An executor cannot issue keys or change permissions.
- **Public channels.** Channels without a key, for visitors' external agents, for example `catalog` (product search and filtering). They are open or closed at the owner's decision (`open` in `system.json`); when the owner tells the agent "close it", the channel is closed.
- MCP tools are registered by the core and plugins (`mcp_tools` in `plugin.json`), with the access level specified.
- All actions through MCP are written to a journal: who (which key), what, when.
- The core's base tools: reading `system.json`, the constitution and the list of skills; content (create, change, delete, find); taxonomies; media; settings; users; plugins and themes (list, enable, disable, build); management of executor keys; system status and logs.

### 7.15 Admin panel and skins
- The admin panel is visually 1:1 with wp-admin (section 10).
- Admin skins are in the core from the first version (section 10.3).

### 7.16 What the core does not have (WordPress leftovers)
XML-RPC, pingbacks/trackbacks, emoji scripts, wp-cron triggered by visitor requests, unlimited revisions, temporary data in the options table with no lifetime, autoload of all options, global variables, support for old versions of PHP/MySQL/browsers. Shortcodes are not a leftover: they are in the core (section 8.6), but page layouts are not built with them; page builders exist for that (section 9). Gutenberg is not a leftover, but it is not part of the core (section 9).


## 8. Themes

### 8.1 Contents
- `theme.json`: name, version, parent theme, menu locations, widget areas, supported content types, customizer settings (colors, fonts, logo), custom fields (`meta_fields`) and content types, if needed.
- `templates/`: templates.
- `assets/`: CSS, JS, images. JS for client-side logic is allowed.
- `src/`: an optional Rust part of the theme (section 8.4).
- Child themes override the parent's templates and styles, as in WordPress.

### 8.2 Template hierarchy as in WordPress
`header`, `footer`, `sidebar`, `index`, `front-page`, `home`, `single`, `single-<type>`, `page`, `page-<slug>`, `archive`, `archive-<type>`, `taxonomy-<tax>`, `category`, `tag`, `search`, `404`, and template parts. The core selects the template by the same rules as WordPress.

Template engine: MiniJinja (Jinja/Nunjucks syntax). Templates are not compiled; they are read at startup and, in `dev` mode, picked up on the fly.

### 8.3 Outputting data in templates
A template does not write SQL and contains no server-side code. It gets dynamic data through template functions provided by the core and plugins. Example, "output the five latest news items":

```jinja
{% for post in query(type="news", limit=5, order="date_desc") %}
  <article>
    <a href="{{ post.url }}">{{ post.title }}</a>
    <time>{{ post.date | date("d.m.Y") }}</time>
    {{ post.excerpt }}
  </article>
{% endfor %}
```

Core base functions: `query(...)` (the query engine, 7.7), `post`, `term`, `menu(location)`, `widgets(area)`, `option(key)`, `meta(object, key)`, `t(text, domain)` (translation), `money(value)` (outputs an amount in the current currency), `url(...)`, `asset(path)`, `user()`. Plugins add their own functions through the `template_functions` role.

### 8.4 Custom theme logic in Rust
If a theme needs logic that the functions of the core and plugins do not provide (a special query, a computation, a custom route), the theme has its own Rust part in `themes/<theme-id>/src/`. It is a plugin that lives in the theme folder and is loaded together with the theme: it registers template functions, routes and fields. The agent builds it together with the other plugins. Such a theme works only as a whole, together with its Rust part.

### 8.5 Block themes
A theme can be a block theme (the page layout is stored as a structure of blocks rather than in templates). This is optional and requires a page builder (section 9).

---

### 8.6 Shortcodes
- Shortcodes are part of the core, with the same syntax as in WordPress: `[name attr="value"]`, `[name]...[/name]`, nesting, and the `[[name]]` escape.
- A shortcode is a plugin role (`shortcode`). It is registered by plugins and by the Rust part of a theme. A theme can have its own `shortcodes` module in `themes/<theme-id>/src/`, which the agent extends at the owner's request ("I need a shortcode that outputs such-and-such by id").
- Each shortcode declares in `plugin.json` (or in `theme.json`, section `rust`) a schema of its attributes (names, types, required or not, defaults), whether it accepts content and, if needed, the capability it requires. Attributes go through core validation like any other input (section 18). An invalid shortcode outputs nothing and writes a warning to the log, but does not break the page.
- The core parses shortcodes at render time: in post content (after auto-paragraphs, as in WordPress), in text widgets, in fields where this is allowed, and in theme templates (the `do_shortcode` filter and the `shortcode("name", id=5)` function).
- The core escapes shortcode output by default; a shortcode declared with `"output": "html"` goes through the core sanitizer.
- A shortcode gets data only through the core API (the query engine, metadata, options), with no SQL of its own.
- In the classic editor, shortcodes are inserted as text, as in WordPress.
- The list of all registered shortcodes with their attributes is available to the agent through MCP (`shortcodes.list`) and the CLI (`wprust shortcodes`). How to build shortcodes is described by the `wprust-shortcode` skill.

## 9. Page builders (Gutenberg, custom "Elementors")

- A page builder is a plugin with the `page_builder` role. It provides an editor in the admin (JS in the browser) and a Rust renderer that turns the saved layout into HTML.
- The layout is stored as structured JSON, not as HTML with shortcodes.
- Elements (blocks, builder widgets) are plugins with the `builder_element` role: a description of the element's fields, an editor interface (JS), and a Rust renderer. Anyone can make their own element or an entire page builder of their own and sell it as a plugin.
- Gutenberg is one of the possible page builders: an optional plugin that can be connected.
- Limitations: a page builder works only with its own layout type and with the content types where it is enabled; the renderer does not execute user code from content.
- A page builder is not part of the draft version. The core only lays down the `page_builder` and `builder_element` roles and a place to store the layout.

---

## 10. The admin

### 10.1 1:1 with WordPress
The admin looks and behaves like wp-admin: the left menu, the top bar, the dashboard, list screens with filters and bulk actions, edit screens, the media library, users, profile, settings, Dashicons. A person must not be able to tell it from WordPress, except for the WP Rust logo.

The markup is generated by the server (Rust + admin templates). JS is used wherever WordPress uses it (menu, media, metaboxes, editor).

### 10.2 Classic editor
The base editor is the WordPress classic editor, one to one: TinyMCE with the "Visual" and "Text" tabs (Quicktags), the "Add Media" button, the same button bar, metaboxes on the right (publish, categories, tags, featured image), the same embeds. Scripts and styles are taken from the WordPress sources.

### 10.3 Admin skins
- The mechanism is like "Admin Color Schemes" in WordPress, built into the core from the first version.
- A skin is a folder in `admin-skins/` (`skin.json` + `skin.css` on CSS variables). The bundled skins replicate the standard WordPress schemes.
- The skin is selected in the user's profile, with the default coming from `system.json`. A custom skin is made by the agent, or by a person by hand in CSS.

### 10.4 Where to get it from
The agent downloads the current WordPress from wordpress.org into `resources/wordpress/` and takes from it the admin CSS, Dashicons, color schemes, screen markup, TinyMCE, Quicktags and the media scripts. If possible, it sets up a reference WordPress locally by any means and compares the screens visually.

---

## 11. Borrowing from WordPress

There is no built-in converter of themes or plugins in the system. The agent does everything, following skills.

- **WordPress theme → WP Rust theme.** A person gives the agent a theme zip. Following the `wprust-wp-theme` skill, the agent translates the PHP templates into MiniJinja templates with the same hierarchy; WordPress functions (`the_title`, `the_content`, `wp_nav_menu`, `get_header`, `WP_Query`...) into template functions (8.3); the registration of menus, sidebars and image sizes into `theme.json`; and the real logic into the Rust part of the theme (8.4). CSS and JS are carried over as they are. The result must look identical.
- **WordPress plugin → WP Rust plugin.** A person gives the agent a plugin or describes it. Following the `wprust-wp-plugin` skill, the agent studies the concept and writes the plugin in its image and likeness: reproduce everything, drop what is specified, or make it one to one, as the person says.
- The agents maintain and extend the table mapping WordPress functions to WP Rust functions inside the skill itself.

---

### 11.1 Re-implementation instead of import
WP Rust has no import and no separate converter program. It has **re-implementation**: following the `wprust-implement` skill, the agent moves a live WordPress site into WP Rust in full. The person ends up with the same site, only faster; in places slightly modified, but familiar.

- Input: a zip archive of the site files (Duplicator or any other method) and a database dump, placed in `resources/implementation/<site-id>/` or passed to the agent in another way.
- Only the agent does this, following skills; there is no re-implementation service or plugin in the core.
- Order: research with no changes (a map of the database, a map of the site, analysis of the theme and plugins with the `wp-reverse` skill) → a plan `implementation/<site-id>/PLAN.md` agreed with the person → theme, required plugins, data, URLs and redirects, verification → a report `implementation/<site-id>/REPORT.md`.
- Everything is built around the theme: the theme defines pages, templates, menus, widget areas and settings.
- WordPress user passwords are carried over as they are: the core understands WordPress hashes (phpass, bcrypt `$wp$`) and rehashes them to argon2 on first login.

## 12. Skills and how an agent enters the system

Every agent starts work on a site in the same way:
1. Reads `system.json` (through MCP or as a file).
2. From `system.json` learns where the constitution (`constitution`), the knowledge library (`knowledge_dir`) and the skills folder (`skills_dir`) are.
3. Reads the constitution, then the knowledge library `knowledge/` (what exactly this site consists of), looks at the list of skills in the folder, and loads those needed for the task.

Order of entry: `system.json` → `CONSTITUTION.md` → `knowledge/` → the needed skills.

Skills are not listed in `system.json`; only the folder is specified. Each skill is a folder with a `SKILL.md`.

The base set:
- `wprust-concept` — how the system is organized: the laws, `system.json`, plugins, themes, pipelines, metadata, MCP channels.
- `wprust-plugin` — how to create a plugin: scaffold, `plugin.json`, roles, stages, tests, place in the order, wiring.
- `wprust-derive` — how to make a new plugin in the image and likeness of an existing one (from its `PLUGIN.md`). Example: there is a shop bot for Telegram and a bot for booking clients is needed; the agent takes the shop bot as its basis.
- `wprust-theme` — how to make a theme: hierarchy, template functions, the Rust part of a theme, child themes.
- `wprust-wp-theme` — porting a WordPress theme from a zip (section 11).
- `wprust-wp-plugin` — porting a WordPress idea or plugin (section 11).
- `wprust-admin` — how to add a page, metabox, list column or menu item to the admin in the WordPress style.
- `wprust-deploy` — installation on a server, updates, rollback.
- `wprust-mcp` — access levels, issuing keys to executors, opening and closing public channels.
- `wprust-security` — the security laws (section 18) for those who write plugins and themes.
- `wprust-shortcode` — how to create a shortcode from the owner's description (section 8.6).
- `wprust-implement` — re-implementing a live WordPress site in WP Rust in full (section 11.1).
- `wprust-git` — the agent's work through git: task plan, commits, tags, branches, rollback, database snapshots (law 14).
- `wprust-rest` — how to make a REST route for a specific task (section 23).
- `wprust-plugin-review` — checking a plugin or theme before installation: signs of malicious code, a report template (section 26).
- `wprust-security-review` — a two-stage check (malice, vulnerabilities), the WP Rust threat model, checklists from open sources (section 26.12).
- `wprust-security-patch` — closing vulnerabilities on its own: find, fix minimally, run the pipeline, notify (section 26).
- `wprust-instances` — deployment layouts: everything on one server, front end on a server + management at home, API only, a local system with no front end (section 25).
- `wprust-seo` — technical SEO: rules for those who write themes, plugins and content (section 24).
- `wp-reverse` — reverse engineering of WordPress plugins and themes: a code analyzer and the porting procedure; `wprust-wp-plugin` and `wprust-wp-theme` start from it.

Every plugin has a `PLUGIN.md`: the concept in plain language (task, entities, scenarios, roles, stages) and a section "how to make another plugin on this basis".

---

## 13. Build, run, deploy

### 13.1 Build
- The core, plugins, providers and the Rust parts of themes are built by one Cargo workspace with one pinned compiler version (`rust-toolchain.toml`).
- Plugins are loaded by the core as dynamic libraries. The core/plugin boundary goes through a stable interface (for example, `abi_stable` or a custom layer with a C ABI); the choice is up to the agent, with the rationale given in the report.
- `build.lock` pins the compiler version, the core version and the hash of each plugin.
- One plugin changed = that plugin is rebuilt + a graceful restart of the process. Templates and CSS need no restart.

### 13.2 Deployment
- No Docker. A plain binary on the server, a systemd service, nginx in front of it (TLS, static files from `uploads/` and `assets/`).
- A Docker image is a future packaging for those who want "one button"; it is not being made now.
- Target scenario: a person gives their agent SSH access to a server; the agent, following the `wprust-deploy` skill, installs everything itself and returns the address of the finished site and the MCP administrator key.

### 13.3 CLI
A minimal CLI for installation and maintenance (the agents' main work goes through MCP):
- `wprust install` — first installation: database, migrations, first user, MCP administrator key.
- `wprust verify` — check `system.json`, `build.lock`, the plugin order, route and hook conflicts.
- `wprust build` — build, update `build.lock`, migrations.
- `wprust test [plugin]` — tests.
- `wprust plugin new <id>` — a plugin scaffold with `plugin.json`, `PLUGIN.md`, tests.
- `wprust order` — show the plugin order and the pipelines with their stages.
- `wprust serve [--dev]` — run.
- `wprust mcp admin-key` — issue a new administrator key (the old one is revoked).

All output is also available as JSON (`--json`).

---

## 14. Updates

- The core is versioned by semver; contracts (roles, hooks, pipelines, template functions, MCP tools) have their own version. A plugin declares the compatible range of core versions.
- By default, updating is automatic: the agent or a built-in mechanism gets the new version, rebuilds the site build, runs the tests, does a graceful restart, and on failure rolls back and writes a report.
- The owner can disable auto-update (`updates.auto: false`) or choose another update provider (`updates.source`), for example their own fork or an agency.

---

## 15. The first plugin: a shop bot for Telegram

### 15.1 What it is
A shop that works through a Telegram bot. The owner gets a site and a shop in Telegram on the same data, or just the bot.

### 15.2 The source
`resources/` holds the working engine of the project owner's shop bot, written in Node.js. It is reference material, not code to run (law 1).

The agent:
1. Studies the whole engine: entities, buyer and administrator scenarios, bot commands and menus, payment, data storage, webhooks.
2. Describes the concept in `PLUGIN.md`.
3. Rewrites it in Rust as a WP Rust plugin using the core's facilities: content types and typed metadata for products, the query engine for the catalog and search, `Money` and currencies, translations, the scheduler, settings pages in the admin, MCP tools.
4. The buyer-facing behavior matches the original engine. Differences go in the report.

### 15.3 A basis for other bots
The common part (connection to Telegram, webhooks, menus, dialogs, languages, bot settings) is separated from the shop part (catalog, cart, orders, payment) and described separately in `PLUGIN.md`, with a section "how to make another bot on this basis". Whether to extract the common part into a separate plugin or keep it inside is for the agent to decide and note in the report.

---

## 16. Name and license

- The project is called **WP Rust**; the binary, crates and folders use `wprust`.
- "WP" is the common abbreviation for WordPress-style software; the project is not affiliated with the WordPress Foundation and does not use the WordPress name or logo for itself.
- The project's own code is under the MIT license (`LICENSE`). Files carried over from WordPress and other GPL projects keep their license; the list is in `THIRD-PARTY-NOTICES.md`.
- The official build comes from the owner's repository, https://github.com/realmag777/wordpress-on-rust.

---

## 17. Assignment for the first draft version

### 17.1 How to work
Do not split the work into stages and do not stop for confirmations. Read the document, build the first draft version of the whole system as far as you can, and at the end give the signal: "Done, take a look at what I made". After that the project owner reviews it, edits the document and gives the next assignments (themes, plugins to port, etc.).

Where the document is unclear or a decision has not been made, the agent makes a sensible choice itself and records it in the report, in the section "decisions I made".

### 17.2 What the draft version includes
Listed in order of importance. If something does not get done, it is better to have the top items working than everything half done.

1. **Core:** loader, `system.json` with a JSON Schema, `plugin.json`, `build.lock`, order check, hooks and pipelines, routing, users and user roles from JSON, data providers (MariaDB and SQLite), typed metadata, content types and taxonomies, a query engine with facets, settings, the scheduler, transient data and a cleaner, media with the limits from `system.json`, languages on `.po/.mo`, currencies (one by default, a currencies page when a second is added).
2. **Admin 1:1 with WordPress:** login/registration/password recovery with the WP Rust logo, dashboard, menu, posts and pages (list and edit with the classic editor), media library, categories and tags, users and profile, settings (General, Reading, Media, Permalinks), skins, the currencies page, the scheduler page.
3. **Themes:** the template hierarchy, template functions, child themes, the Rust part of a theme. One base news-site theme (a home page with the five latest news items, single post, archive, category, search, 404).
4. **MCP server:** administrator (one key), executors (temporary keys with permission profiles), public channels (open/close), the log, the core's base tools.
5. **Skills:** `wprust-concept`, `wprust-plugin`, `wprust-theme`, `wprust-mcp`, `wprust-deploy` (the rest from section 12 can be stubs).
6. **CLI** from section 13.3.
7. **A shop bot for Telegram** (section 15), if there is an engine in `resources/`. If not, skip it and say so.

Gutenberg, a page builder, Docker and a marketplace are not part of the draft version.

### 17.3 Rules
1. Comments in code are in English only.
2. No changes outside the project folder (system settings, third-party services, keys) without the project owner's consent.
3. If you found a problem that you did not solve, put it in the report as "found, not done".
4. Statements in the report only if verified: what was run, what passed the tests, what was opened in a browser.

### 17.4 The report at the end
- How to run the system from scratch (commands).
- What works (verified), what is partly done, what is not done.
- Decisions made by the agent on its own, with a short explanation.
- What was compared with the WordPress reference and where there are differences.
- Questions for the project owner in plain language: the problem, the options, what you recommend.

---

## 18. Security

### 18.1 Principle
The core is the only gateway. A plugin or theme may be badly written, but the backend must not become leaky because of that. Whole classes of vulnerabilities are impossible by construction: the plugin simply has nothing to build them with.

### 18.2 The security laws
1. **Input.** A plugin never receives a raw HTTP request. Every route, AJAX handler, webhook, admin page with a form and MCP tool declares in `plugin.json` a schema of its input data (fields, types, lengths, formats; JSON Schema). The core parses and validates the input against the schema; whatever fails is discarded before the plugin is called. Fields not described in the schema never reach the plugin. Of the request headers, only those listed in the route declaration reach it.
2. **Permissions.** Every route, handler, admin page and MCP tool declares the required capability (`capability`). The core checks the capability before calling the plugin. Without a declared capability, registration fails. An open route (a webhook) declares this explicitly: `"capability": "public"`.
3. **CSRF.** All state-changing requests from a browser (POST, PUT, PATCH, DELETE with a session cookie) are protected by a token automatically, at the core level. A request with a session cookie but without a valid token is rejected before the plugin is called.
4. **SQL.** Plugins work with data only through the core's query engine, the metadata API and a structured API for their own tables (select, insert, update, delete by a description of fields and conditions); providers build only parameterized queries. Raw SQL is not available to plugins.
5. **Output.** Templates escape everything by default. Raw HTML is output only through the core sanitizer with a whitelist of tags (the `safe` filter in templates also goes through the sanitizer).
6. **Files, network, processes.** A plugin does not access them directly. Files only through the core's media/storage API with the rules from `system.json` (types, sizes, content inspection, a ban on executable files and path traversal). External HTTP requests only through the core's client with an allowlist of addresses in `system.json` (`security.http_allowlist`, SSRF protection: internal addresses are forbidden). Plugins are forbidden to launch processes.
7. **Build-time control.** For plugins, themes and providers: `#![forbid(unsafe_code)]`; a ban on direct `std::fs`, `std::net`, `std::process` and raw SQL drivers through clippy `disallowed-methods` / `disallowed-types`; dependency checks through `cargo-deny` (a whitelist of crates, known vulnerabilities). A violation = the build fails and the plugin is not loaded.
8. **Sessions and login.** Sessions without object serialization (a random token, only its hash in the database), `HttpOnly` + `Secure` (on https) + `SameSite` cookies, a new session after login, a login attempt limit and a delay against brute force.
9. **Limits and headers.** Rate and request-size limits, timeouts, security headers (a default CSP for the admin, `X-Frame-Options`, `X-Content-Type-Options`, `Referrer-Policy`, HSTS on https). The values are in `system.json` (`security`).
10. **MCP and injections into agents.** Everything that comes from site content (posts, comments, reviews, orders, form fields) is given to agents only as data with a mark of its source, never as instructions. State-changing and dangerous tools are available only to the administrator or to explicitly allowed executor profiles. Public channels only read (a tool in a public channel must be `readonly`).
11. **Security log.** Permission denials, validation errors, CSRF, failed logins and lockouts, SSRF denials, actions through MCP. The retention period is in `system.json` (`security.log_keep_days`), cleaned by the system cleaner.
12. **Output: no "legitimate holes".** A plugin can register a perfectly legitimate REST route that leaks products, orders and user data. So every output (REST, route, MCP tool) must have a response schema (`output`); the core strips from the response everything that is not declared and checks the types. Fields with personal and commercial data (email, phone, address, buyer name, order, amount, payment, token, key, password) are considered sensitive (`"x-sensitive": true` or by field name). A public output (`capability: "public"`, a public MCP channel) with sensitive fields does not build without the owner's explicit approval in `system.json` (`security.approved_exposures`). Lists in public outputs must have `maxItems`, so that the whole database cannot be dumped through them. During review (section 26.12, stage 2) the agent answers for every output: what is returned, to whom, how it is filtered by data owner (IDOR), and whether everything can be pulled out by enumeration.
13. **Tests.** The core ships with tests that verify that a plugin with typical mistakes (no permission check, an attempt at raw SQL, direct file access, `unsafe`) does not build or cannot do harm.

The rules for agents that write plugins and themes are collected in the `wprust-security` skill.

---

## 19. Git and data snapshots

- Before a task, the agent writes a plan in `tasks/<task-id>.md`: goal, steps, the status of each step. A task can be interrupted, switched away from and returned to without starting over.
- Each finished step is a commit with a clear message; a working version is marked with a tag (the site version).
- Alternatives (two design versions, two approaches to a plugin) are made in separate branches.
- Before rewriting, the agent looks at the history and the plan: what has already been done and why. Do not rewrite in circles what already works.
- Rolling back code means returning to a commit or tag.
- Site data (database, uploads) does not live in git. Before state-changing actions on data (migrations during a build, bulk edits, re-implementation), the core takes a database snapshot (`wprust snapshot`); data is rolled back through a snapshot. Snapshot retention periods are in `system.json` (`snapshots`).

## 20. The knowledge library

`knowledge/` is generated by the core from what is actually registered: plugin roles and their contracts; hooks and pipelines with stages and who works at which stage; content types, taxonomies, meta fields with types; template functions and shortcodes with attributes; MCP tools with access levels; REST routes; site routes; user roles and capabilities; installed plugins and the theme with their `PLUGIN.md`. It is generated on every build and by the `wprust knowledge` command; access is through files and the `knowledge.get` MCP tool. The path is given in `system.json` (`knowledge_dir`).

## 21. Cache

- The core provides an object cache: get/set/delete with tags and a time to live, stored in process memory, with tag-based invalidation from hooks (a post changed — the related keys are flushed). The core and plugins use this API.
- The object cache storage is the `cache_backend` plugin role: memory by default, others (Redis, etc.) as plugins.
- Page cache, fragment cache, and CSS/JS minification and concatenation are done by plugins, not by the core. The base page cache plugin: `page-cache`.

## 22. Mail

- The core provides an API for sending mail and a send queue running through the scheduler (retries, a log).
- SMTP is supported at the system level: the core's `smtp` transport is configured in `system.json` (`mail.smtp`: server, port, encryption; the login and password only through environment variables). The `log` transport writes mail to `logs/mail.log` (development).
- Plugins with the `mail_transport` role connect mail services and mailing platforms (APIs of newsletter services, etc.); the choice is made in `system.json` (`mail.transport` = the plugin id). For them too, the core opens the network connection, against an allowlist of addresses (security law 6).
- Mail templates (password recovery, notifications, orders) are translated through .po/.mo and can be overridden by the theme (`themes/<id>/emails/`).

## 23. REST API

- The core supports registering REST routes: the plugin role `rest_endpoint`, addresses under `/api/`.
- By default there is not a single public REST route. No "get all posts" or "get all products", as in WordPress. Each route is built for a specific business task at the owner's request.
- Every route must declare an input and output schema, the required capability or public access, and a rate limit. Everything goes through the core's security shield (section 18); a response that does not match the output schema is not returned.
- Routes are visible in the knowledge library and in MCP. How to make a route is described by the `wprust-rest` skill.

---

## 24. Technical SEO

Technical SEO is provided by the core (law 16). Plugins like Yoast are not needed; plugins may only add to it (for example, generate description texts), but cannot break what the core guarantees.

### 24.1 The core owns `<head>`
- The theme must output `{{ head() }}` and `{{ footer_scripts() }}`, and the `<html>` element must carry the `lang` attribute (`{{ site.locale }}`). Checked at build time: without them the theme does not build.
- `<meta charset>`, viewport, `<title>`, meta description, canonical, robots, hreflang, Open Graph, Twitter Card and JSON-LD are produced by the core. Plugins and the theme add to them through core filters (`seo_title`, `seo_description`, `seo_jsonld`, `head_html`) within permitted limits: `title`, canonical and robots are stripped from their output, so it is impossible to remove the canonical or to set contradicting tags.

### 24.2 SEO fields
Every public content type and term has: an SEO title (`seo_title`), a meta description (`seo_description`), an OG image (`seo_og_image`), noindex (`seo_noindex`), and its own canonical (`seo_canonical`). In the editor this is the "SEO" metabox next to the classic editor.

### 24.3 MCP
Creating and changing public content through MCP requires an SEO title and a meta description (otherwise a validation error). Uploading an image through MCP requires `alt`.

### 24.4 Sitemap and indexing
- XML sitemaps are generated automatically (`/sitemap.xml`): by content type, taxonomy and language (hreflang), with images and lastmod. Entries with noindex are excluded.
- `robots.txt` is built from `seo.robots` in `system.json`; the sitemap link is added automatically.
- Search, utility pages, 404, cart and account (plugins mark their own pages) are noindex by default.
- Catalog filters (query parameters on archives) are noindex by default with a canonical pointing to the main page; combinations allowed to be indexed are set explicitly in `seo.indexable_filters`.
- Pagination: a self-referencing canonical on every page, and `/page/1/` returns a 301 to the main URL.

### 24.5 URLs and response codes
- A single URL format (`seo.url`: trailing slash, lowercase); anything else gets a 301 to the correct variant.
- When the slug of a published entry changes, a 301 from the old URL is created automatically.
- A redirect manager in the core (a table, the admin page "Tools → Redirects", MCP tools), and a 404 log with redirect suggestions.
- Codes: 404 for what does not exist (no soft 404s), 410 for what is permanently deleted, 503 with `Retry-After` in maintenance mode.

### 24.6 Structured data
JSON-LD is generated automatically by content type: WebSite (with SearchAction), Organization (`seo.organization`), BreadcrumbList, Article/NewsArticle, Product with Offer (price and currency via `Money` from a typed meta field), ItemList for archives. Plugins add their own schemas with the `schema_provider` role (the `seo_jsonld` filter).

### 24.7 Speed and Core Web Vitals
- Images: the core outputs srcset and sizes, width and height, WebP sizes, and lazy-loading for everything except the main above-the-fold image; the main image gets `fetchpriority="high"` and a preload.
- Fonts: preload of the main ones (`assets.fonts` of the theme), `font-display: swap`.
- Theme and plugin CSS and JS are included only through the core asset pipeline (`assets` in `theme.json`/`plugin.json`): scripts are `defer` by default, loaded only on the pages that need them, with versions in the URL.
- Response compression (brotli/gzip), caching headers and ETag. Minification and critical CSS are left to plugins; the pipeline provides hook points for them (the `asset_tags` filters).

### 24.8 Semantics
The `{{ breadcrumbs() }}` function, tied to JSON-LD. The audit checks: exactly one H1, alt on all images, no empty links.

### 24.9 Audit
The `wprust seo-audit` command and the `seo.audit` MCP tool crawl the site and produce a report: pages without a title/description, duplicate titles and descriptions, zero or more than one H1, images without alt or without dimensions, broken links, redirect chains, pages missing from the sitemap, lazy loading of the main image, heavy pages. The agent must run the audit after a theme change, after bulk content edits and after an implementation, and fix what it finds.

### 24.10 Settings
The `seo` section of `system.json`: URL format, robots rules, indexable filter combinations, organization data for JSON-LD, title templates by content type. Rules for agents: the `wprust-seo` skill.

---

## 25. Instances and roles

### 25.1 WP Rust is a data management system
- You build a website, a CMS, a CRM, warehouse accounting or an internal system on it: content types, typed metadata, the query engine, plugins, REST and MCP provide this without reworking the core.
- A public front end is optional: a system without a front end works as an admin + API + MCP.
- The system can be built and run on your own computer (Linux, macOS, Windows), not only on a server. The human talks to the agent, and the agent builds and extends the system.

### 25.2 Instance roles
Every running instance knows what it does (`instance.roles` in `system.json`):
- `front` — the public site: theme, pages, public REST routes, public MCP channels, sitemap, robots.txt;
- `admin` — the management interface (and its login page);
- `api` — the management API for other instances (listens on `management.bind`, localhost or a unix socket only);
- `mcp` — management MCP channels (administrator, executors).

Roles can be combined. If a role is absent, its routes physically do not exist: no pages, no login, no response other than a plain 404.

### 25.3 An admin without the word "admin"
The path to the admin is set in `system.json` (`admin_path`) and by default is generated randomly at installation. No `/wp-admin`, `/admin`, `/login`. The login lives inside the admin path (`/<admin_path>/login`). If the instance does not have the `admin` role, there is no admin and no login at all; the admin path is not mentioned in robots.txt or in the front-end markup.

### 25.4 Split deployment: front end on the server, management at home
- Server: roles `front` (+ `api`). Through nginx only 80/443 are open to the outside, and only the front end.
- The server's management API listens only on `management.bind` (for example `127.0.0.1:9100`); the port is closed by the firewall.
- At home: an instance with the roles `admin` + `mcp` connects to the server through an SSH tunnel (`ssh -L 19100:127.0.0.1:9100 user@server`) and manages it through the management API (`remote` in `system.json`).
- The tunnel is only a transport: the management API still requires its own key (a second layer of protection), issued at installation and stored as a hash. WireGuard instead of SSH is possible; in the draft version SSH is enough.
- By default the data lives on the server; the home instance works with it through the management API and keeps only a cache and its own settings locally. A "publishing" mode (data at home, only the finished result is pushed to the server) is a future option.
- The admin and MCP show which remote instance the home instance is connected to and which roles it has.

### 25.5 Headless
- An instance can be API-only: anyone can build the front end on REST routes that the owner has ordered for the task.
- An instance can be a front end only, taking its data from another WP Rust instance through the management API (a future option, not implemented in the draft version).

### 25.6 Security for all variants
The management API, the MCP administrator and the executors go through the core shield like everything else. A public instance trusts nothing that comes from outside, even if it looks like a request from the home instance: without the management API key the request is not executed. How to deploy the required setup is described by the `wprust-instances` skill.

---

## 26. Plugin and theme lifecycle

### 26.1 Principle
WP Rust has no "download a ready-made plugin and install it". A plugin or theme is installed only from open source code, only after review by an agent, and only by building in place. The source code a plugin is built from is always kept in the system, and the system closes discovered vulnerabilities itself, even if the plugin author or agency disappeared long ago. A centralized update source may not exist, so every site knows how to protect itself.

An honest caveat for agents: no review gives 100%. Protection rests on layers: build-time restrictions, agent code review, declared permissions, runtime restrictions of the core, rollback, self-repair. If one layer misses something, the others must not let harm be done.

### 26.2 Source code only
- Plugins and themes are installed only from open sources: a git repository or a source archive that the agent can read in full.
- Prebuilt binaries (.so, .dll, .dylib, .a, .rlib, executables, obfuscated server-side code) are never accepted.
- The version is pinned by the exact commit hash (40 characters), not by a branch or tag.

### 26.3 Sources are always kept in the system
- Exactly the code a plugin or theme was built from lies in `plugins/<id>/` (`themes/<id>/`) with `Cargo.lock`; dependencies are kept in the shared `vendor/` of the build.
- The folder of every plugin and theme is a git repository (the repository directory is `.bsgit`, so as not to be confused with the site's repository): the first commit = the author's reviewed version (branch `upstream`), then local modifications as separate commits (branch `local`) and security fixes (commits `security fix: ...`).
- A plugin can be changed only through these sources and a rebuild. The whole system can always be rebuilt from what lies on the server.

### 26.4 Installation only through the agent
`wprust plugin install` / `wprust theme install` and the `plugins.install` MCP tool run the whole pipeline (26.5). Connecting by hand, bypassing the pipeline, is possible only if the owner allowed it in `system.json` (`security.install_policy: "allow_unreviewed"`); such a plugin is marked "not reviewed" in the admin and in MCP.

### 26.5 Installation pipeline
1. **Quarantine**: the sources are downloaded to `quarantine/<id>@<commit>/` and are not connected to the system.
2. **Automatic checks**: the build rules of section 18 (forbid unsafe, a ban on direct `std::fs`/`std::net`/`std::process` and SQL), `cargo-deny` (crate allowlist, vulnerabilities, licenses), a search for suspicious things (binaries, encoded strings, base64/hex blocks, dynamically assembled addresses, conditions on dates and domains, `build.rs` and procedural macros, routes and MCP tools outside `plugin.json`).
3. **Agent review**: the agent reads all the code and writes `reviews/<id>@<commit>.md` (what it does, permissions, findings, verdict: `approve` / `reject` / `approve_with_owner`). The `wprust-plugin-review` skill.
4. **Permissions in plain language**: the owner is shown what the plugin will get; sensitive permissions (orders, customers, payment, users, external addresses) require an explicit "yes".
5. **Isolated build**: no network (`--offline`, dependencies downloaded and checked beforehand), with an empty environment (no site secrets), as a separate user if one exists.
6. **Verification by running**: the plugin's tests, core contracts, security tests, a trial load.
7. **Connection**: the sources are moved to `plugins/<id>/` with the first commit, an entry is added to `system.json` with the commit hash and the review report hash, then rebuild and graceful restart. Failed to come up = rollback to the previous build.

### 26.6 The build remembers what was reviewed
`build.lock` stores the hash of the source tree of every plugin and theme and a link to the review report. The loader does not start a plugin whose sources do not match the recorded ones: an event goes to the security log, the owner is notified, the plugin is not loaded (the rest of the site keeps working).

### 26.7 Updates from the author
The same pipeline; the agent reviews the difference between the installed commit and the new one. New permissions, addresses and MCP tools require the owner's confirmation. The update is merged with local modifications (`git merge` on top of our own commits). Auto-updating to unreviewed code is forbidden.

### 26.8 Closing vulnerabilities on its own
Sources of information: dependency vulnerability databases (RustSec) matched against `Cargo.lock`, new commits and advisories of the author's repository, the WP Rust registry (format reserved), a report handed to the agent manually. Checked on the scheduler's schedule (`security.vuln_check_schedule`) and on an event.
1. The core finds the affected plugins and calls the maintenance agent (26.9).
2. The agent locates the vulnerable spot in the stored sources.
3. If the author has a fix: exactly the fixing changes are taken and applied on top of the local version.
4. If there is no fix: the agent makes a minimal targeted fix, without rewriting the plugin or breaking local modifications.
5. A separate `security fix: ...` commit with a link to the report, then the full pipeline: automatic checks, isolated build, tests, connection, graceful restart, rollback on failure.
6. The owner receives a notification: what was found, what was fixed. Confirmation is needed only if the plugin's behavior or permissions change.
7. If it failed or the sources are corrupted: the plugin is put into safe mode (`security.safe_mode`: disable), and the owner gets an explanation in plain language and options.
`security.auto_patch: false` — the agent prepares the fix and waits for confirmation.

### 26.9 The maintenance agent
The core does not repair code itself. `system.json` (`maintenance_agent`) says whom to wake: `{ "type": "webhook" | "api", "endpoint_env": "...", "key_env": "..." }`. The core hands over the task (what was found, which plugin, a link to the report) and a temporary executor key with the `security-maintainer` profile (rights only to plugin sources, build and restart). If the agent is not configured or did not respond, the owner is notified through all configured channels (admin, email, Telegram).

### 26.10 Runtime boundaries
Regardless of the reviews, the core holds the boundaries: a plugin does not go beyond its declared permissions (`permissions` in `plugin.json`), does not call undeclared addresses, does not read data outside its rights. A violation = an entry in the security log and, according to the `security.on_violation` rule, automatic disabling of the plugin.

### 26.11 Themes
All of this is the same for themes: the Rust part of a theme goes through the pipeline as a plugin and is stored the same way; the theme's templates and JS are reviewed by the agent; external scripts only from declared domains, and they go into the CSP.

Skills: `wprust-plugin-review` (reviewing a plugin or theme, signs of malicious code, a report template) and `wprust-security-patch` (how to locate the vulnerable spot from a report, a minimal fix that respects modifications, the pipeline, notifying the owner).

### 26.12 Two-stage review: disinfection and closing holes
On installation, on every update, on a self-made fix and periodically (`security.recheck_schedule`) the agent checks the code in two independent stages: first "is this an enemy" (maliciousness), then "are there holes in otherwise normal code" (vulnerabilities). Honestly: compile-time checks and agent review greatly narrow the attack surface but do not make an attack impossible; a logic backdoor passes any compiler. That is why both stages are mandatory, and the core holds its runtime boundaries independently of them.

**The threat model** is built not from generic words but from the `knowledge/` and `plugin.json` of the specific plugin (`wprust plugin threat-model <id>`):
- inputs: only what the core provides through hooks, routes, shortcodes, REST, MCP tools, cron, webhooks;
- outputs: the core's HTTP client (only addresses declared in `permissions.http` and approved), the core's mail, files through the core API, MCP, route responses;
- rights: what the plugin declared and what the owner approved.
Anything in the code that tries to go beyond this model is a finding.

**Stage 1 — maliciousness.** Sending data to undeclared addresses (including covertly: images, DNS, URL parameters, third-party scripts); hidden accounts, keys, routes, MCP tools, "back doors" behind a secret parameter; privilege escalation, disabling checks; deleting, corrupting or encrypting data; "bombs" triggered by date, domain, number of orders, a remote command; obfuscation; in theme JS, interception of order and payment fields, keyloggers, third-party scripts, miners.
Decisions: clean — go to stage 2; malicious code found — the plugin is **rejected entirely** (the code of an author caught planting a backdoor cannot be considered honest in the rest either); **disinfection** only by the owner's explicit decision: the agent cuts out the malicious parts, re-checks the rest to a raised standard (every function, every dependency), then stage 2; the report states separately what was cut out, why it is dangerous, and what could have happened.

**Stage 2 — vulnerabilities.** Legitimate holes in the outputs (what every REST route, route, MCP tool, shortcode and template function returns and to whom: products, orders, customers, users; how it is filtered by data owner; whether there is a volume limit; a public output with sensitive data = a finding); logic bypasses (permissions in the wrong place, access to other people's objects by id — IDOR, wrong order of checks); trusting input (data bypassing the schema, output without escaping, HTML bypassing the sanitizer); money and orders (price or quantity coming from the client, races in payment and stock, repeated coupons, rounding); secrets in code and logs, leaks in errors; denial of service (heavy queries without limits, infinite loops); dependencies with vulnerabilities and `unsafe`; in a theme, XSS in JS, unsafe DOM, third-party scripts without SRI.
What is found is closed with a minimal targeted fix in a separate `security hardening` commit, then the full pipeline. If the fix changes behavior or permissions, the owner's confirmation comes first.

**Independent second review.** For plugins with sensitive permissions (orders, customers, payment, users, external addresses, MCP tools with write access) both stages are repeated by a second agent that has not seen the first report (`reviews/<id>@<commit>.second.md`). The verdicts are compared; a disagreement = the owner's confirmation.

**Tools** (they do not replace the agent reading the code): cargo-deny/cargo-audit, cargo-geiger, clippy with security rules, semgrep, eslint-plugin-security for theme JS; the results go into the report.

**Report to the owner** in plain language: "plugin X reviewed; found: ...; done: ...; the plugin works, tests passed" or "plugin rejected because ...". The full technical report is in `reviews/<id>@<commit>.md`. The `wprust-security-review` skill is assembled from open sources (OWASP Code Review Guide, ASVS, Top 10, Cheat Sheet Series, CWE Top 25, RustSec, semgrep rules) with a section on the WP Rust threat model and typical attacks on stores; every real finding adds a pattern.

### 26.13 Updates: no trust by history
- There are no centralized updates. The site subscribes to the repository of every plugin and theme (address and branch in `system.json`, `source.track`) and checks on a schedule whether a new version has appeared.
- A repository earns no trust for past merits: every new version is reviewed as strictly as the first one (the author's account could have been hacked, the project could have been sold).
- Order: 1) the new code goes to quarantine and is compared via the internal git with the installed author version (added, changed, deleted; new functions, permissions, addresses, dependencies); 2) stage 1 over all the code with attention to the difference; 3) stage 2; 4) our commits (modifications, security fixes, cut-outs) are applied on top of the author's new version, and it is verified that no closed hole and no cut-out backdoor has returned; if the author fixed on their own what we closed, our patch is dropped; 5) a short re-check of the resulting code; 6) isolated build, tests, trial run, connection, graceful restart, rollback on failure.
- New permissions, external addresses, MCP tools or a change of behavior = the owner's confirmation before connecting. Everything else passes automatically; the owner receives a short notification: which version, what is new, what was checked, what of their own modifications was preserved.
