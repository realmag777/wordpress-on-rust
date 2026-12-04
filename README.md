# WP Rust — WordPress on Rust

**WP Rust** is an experimental CMS written in Rust that keeps the WordPress model — content types,
taxonomies, meta, hooks, themes with the template hierarchy, shortcodes, widgets, menus and the wp-admin
look — but is built from the ground up to be **run by AI agents**. Everything a site is made of is
declared in one file, every input and output has a schema, plugins and themes are compiled Rust, and a
site is checked as a whole before it starts.

![WP Rust architecture: AI agents talk to the Rust core over MCP, people use wp-admin; plugins and themes plug into the core; data lives in MariaDB or SQLite](docs/architecture.webp)

> **Status: experimental.** This is a working draft built by an AI coding agent (Claude) from a written
> specification ([`CONSTITUTION.md`](CONSTITUTION.md)) under the direction of Rostislav Sofronov. It runs
> real sites in tests, but APIs, schemas and file formats may still change. Do not use it for
> production sites you cannot afford to rebuild.
>
> **Demo content:** the `husky-storefront` theme and `tools/husky-demo-setup.mjs` rebuild the
> [HUSKY Products Filter](https://demo.products-filter.com) WooCommerce demo shop 1:1 on WP Rust, with
> its own shop, product filter and Storefront-like theme.

---

## Why

WordPress is easy to extend but hard to keep safe and predictable: any plugin can touch the database,
the file system and the network, the site's composition lives in a database, and nothing tells an agent
what is allowed. WP Rust keeps what people like about WordPress and changes the foundation:

- **One source of truth.** [`system.json`](system.json) lists the plugins (with their order), the theme,
  data providers, languages, currencies, security settings and instance roles. What is not in
  `system.json` does not exist.
- **Declared, then verified.** A plugin declares in `plugin.json` every route, hook, admin page, MCP tool,
  meta field and table it registers. The core loads the compiled plugin, compares what it actually
  registers with the declaration and refuses to load it on any difference.
- **Security by construction.** Plugins never see a raw HTTP request, never run SQL, never touch files,
  sockets, processes or environment variables directly — the core is the only gateway. Build-time rules
  (`#![forbid(unsafe_code)]`, clippy `disallowed-*`, `cargo-deny`) make whole classes of bugs impossible.
- **Money without floats**, typed meta, real cron, transients with a cleaner, snapshots before data
  migrations.
- **Agents are first-class users.** An MCP server with 107 tools, a generated description of the site
  (`knowledge/`), and skills (`skills/`) that teach an agent how to build plugins and themes, port
  WordPress plugins, review third-party code and deploy.

## What is inside

**Core** (`core/`, one binary `wprust`)
- Content: posts, pages and custom content types, taxonomies and terms, typed meta, revisions,
  comments and reviews with moderation, menus, classic widgets, shortcodes, media library with image
  sizes and WebP conversion, WXR import/export.
- Users and roles with capabilities, argon2 passwords (WordPress password hashes are accepted and
  rehashed), sessions, login limits.
- Query engine with typed meta filters, taxonomy filters and facet counts; portable SQL through data
  providers (MariaDB/MySQL, SQLite).
- i18n with `.po`/`.mo` files and plural forms; currencies and a price pipeline built on a `Money` type.
- SEO: titles and meta, canonical and hreflang, JSON-LD, breadcrumbs, XML sitemaps, redirects and
  automatic `410 Gone` for deleted content.
- Object cache, mail queue with SMTP, scheduler, transients and a cleaner, snapshots, Site Health.
- wp-admin 1:1: dashboard, posts and pages lists with Quick/Bulk Edit, classic editor (TinyMCE +
  Quicktags), media, menus, widgets, users, settings, plugins and themes screens, nine admin color
  schemes (`admin-skins/`).
- REST gate and an MCP server (JSON-RPC) with scopes, capabilities and untrusted-data marking.
- Instances and roles: one site can run as several processes (`front`, `admin`, `api`, `mcp`), and a
  "home" instance can manage a remote one through a management API.

**Plugins** (`plugins/`, Rust `cdylib` crates)

| Plugin | What it does |
|---|---|
| `shop` | A WooCommerce-like shop: simple, external, variable and grouped products, attributes, cart, checkout, orders, refunds, coupons, shipping zones, taxes, downloads, reports, customer accounts. |
| `product-filter` | HUSKY-style product filter: checkboxes, radio, select, color and image swatches, labels, hierarchy drop-downs, sliders, toggles; facet counts; works without JavaScript. |
| `currency-switcher` | Front currency switcher with exchange rates and per-currency price rules. |
| `bulk-editor` | Bulk editing of products: inline grid, bulk operations with preview, history and rollback, CSV export. |
| `telegram-shop` | A shop inside a Telegram bot on the same products and orders (first draft). |
| `page-cache` | Full-page cache for anonymous visitors. |
| `my-orders` | A test plugin from a "third-party author" with a recorded security review and hardening patch (`reviews/`), used to demonstrate the plugin lifecycle. |

**Themes** (`themes/`): minijinja templates with the WordPress template hierarchy, optional Rust code
for template functions and shortcodes.
- `news-basic` — a news/blog theme.
- `husky-storefront` — the Storefront-based theme of the HUSKY demo shop.

**Agent material**: [`CLAUDE.md`](CLAUDE.md) (entry point), [`CONSTITUTION.md`](CONSTITUTION.md) (the
laws and the specification), `skills/` (20 skills: plugin, theme, MCP, security review and patching,
SEO, deploy, porting WordPress plugins and themes, and `wp-reverse` with a tree-sitter based PHP
analyzer), `knowledge/` (generated on every build).

## Architecture

```mermaid
flowchart LR
  subgraph clients[Clients]
    V[Visitors]
    A[Admins in wp-admin]
    AG[AI agents]
  end

  subgraph core["wprust core — one Rust binary"]
    R[Router and instance roles]
    SEC[Security gate:<br/>schemas, capabilities,<br/>CSRF, rate limits]
    H[Hooks and pipelines]
    Q[Content, meta, query engine]
    ADM[wp-admin screens]
    MCP[MCP server]
    TPL[Template engine<br/>minijinja]
    SVC[Media, mail, cron,<br/>cache, SEO, i18n]
  end

  V -->|HTTP| R
  A -->|HTTP| R
  AG -->|MCP JSON-RPC| MCP
  R --> SEC
  MCP --> SEC
  SEC --> ADM
  SEC --> TPL
  SEC --> H
  H <--> P["Plugins<br/>(cdylib, C ABI + JSON)"]
  TPL <--> T["Theme<br/>(templates + optional cdylib)"]
  H --> Q
  ADM --> Q
  Q --> DP[(Data provider<br/>MariaDB / SQLite)]
  SVC --> DP

  SJ[[system.json]] -.composition.-> core
  BL[[build.lock]] -.verified hashes.-> core
```

### A request

1. The router matches the URL against routes that exist for the roles of this instance (`front`,
   `admin`, `api`, `mcp`).
2. The security gate validates the input against the schema the route declared, checks the
   capability, the CSRF token and rate limits — before any plugin code runs.
3. The core resolves the main query (archive, single, search, term), runs the hooks and pipelines
   (for example the price pipeline: base price → sale → currency → rounding), and renders the theme
   template found through the WordPress template hierarchy.
4. Plugins are called through their declared hooks, shortcodes, template functions, routes and MCP
   tools. Everything they need — content, meta, their own tables, HTTP, mail — they get from the core's
   host API.

### Plugins: a tiny C ABI carrying JSON

A plugin is a Rust `cdylib` built with `crates/wprust-sdk`. It exports two symbols:
`wprust_build_info()` (ABI, rustc and SDK versions, checked against `build.lock`) and
`wprust_plugin_entry()`. Every call in both directions is `call(method, json) -> json`; each side frees
only its own buffers, so allocators never mix, and the boundary stays stable while the core's internal
types evolve (`crates/wprust-types/src/abi.rs`).

```rust
use wprust_sdk::prelude::*;

#[derive(Default)]
struct Hello;
impl Plugin for Hello {
    fn register(&mut self, r: &mut Registrar) -> PResult<()> {
        r.filter("the_title", |_host, v, _args| Ok(v));
        Ok(())
    }
}
wprust_sdk::export_plugin!(Hello);
```

### Build: the site is checked as a whole

`wprust build` is the only way code gets into a site:

```mermaid
flowchart LR
  S[Sources of core,<br/>plugins, themes] --> C1[Security checks:<br/>forbid unsafe,<br/>disallowed APIs,<br/>cargo-deny]
  C1 --> C2[Tests of the core<br/>and of every plugin]
  C2 --> C3[Compile]
  C3 --> C4[build.lock:<br/>hashes of sources<br/>and binaries]
  C4 --> C5[Snapshot, then<br/>data migrations]
  C5 --> C6[Load check:<br/>registrations ==<br/>plugin.json]
  C6 --> C7[knowledge/<br/>regenerated]
```

At start the core compares the sources with `build.lock` and does not load a plugin whose sources
changed after the build. Third-party plugins are installed only from source pinned to a commit, after a
review (`skills/wprust-plugin-review`), and can be patched in place (`skills/wprust-security-patch`);
prebuilt binaries are never accepted.

### Data

`crates/wprust-data` defines the provider interface and a schema DSL; the drivers live in
`providers/` (MariaDB/MySQL and SQLite). The core produces portable SQL through a dialect; plugins
declare their own tables in `plugin.json` and use a structured table API — they never write SQL.

## Repository layout

| Path | What is there |
|---|---|
| `core/` | The `wprust` binary: core modules (`src/`), wp-admin templates, help and assets |
| `crates/` | `wprust-types` (shared types, ABI), `wprust-sdk` (plugin SDK), `wprust-data` (provider interface) |
| `providers/` | Data providers: `mariadb`, `sqlite` |
| `plugins/` | Plugins (each with `plugin.json`, `PLUGIN.md`, sources and tests) |
| `themes/` | Themes (`theme.json`, templates, assets, optional Rust code) |
| `admin-skins/` | wp-admin color schemes |
| `schemas/` | JSON Schemas of `system.json`, `plugin.json`, `theme.json` |
| `skills/` | Instructions for agents (`SKILL.md` each) |
| `knowledge/` | Generated description of this site (content types, routes, MCP tools, hooks) |
| `reviews/` | Security reviews of third-party plugin versions |
| `tests/` | Integration fixtures: `bad-plugins` (must be refused by the build), plugin sources for lifecycle tests |
| `tools/` | Development scripts: rebuild, browser end-to-end suites (`tools/e2e`), demo setup, parity checks |
| `tasks/specs/` | Specifications of the shop, filter, currency switcher and bulk editor |
| `deploy/` | systemd unit, nginx config, Debian install script |

The donor material the specification mentions (`resources/`: WordPress sources, plugins used as
reverse-engineering input, the original Telegram bot engine) is not part of this repository.

## Quick start (Docker)

WP Rust builds and runs on Linux. On Windows or macOS use a Linux container:

```sh
docker network create wprust
docker run -d --name wprust-db --network wprust \
  -e MARIADB_ROOT_PASSWORD=change-me -e MARIADB_DATABASE=wprust mariadb:11
docker run -d --name wprust-dev --network wprust -v "$PWD":/site -p 8260:8260 \
  rust:1.97.1-bookworm sleep infinity

echo 'DB_DSN=mysql://root:change-me@wprust-db:3306/wprust' > .env

docker exec wprust-dev sh -c 'cargo install --locked cargo-deny'
docker exec wprust-dev sh -c 'cd /site && cargo build -p wprust && cp target/debug/wprust /usr/local/bin/'
docker exec wprust-dev sh -c 'cd /site && wprust install && wprust build --debug'
docker exec -d wprust-dev sh -c 'cd /site && wprust serve --dev'
```

Open <http://127.0.0.1:8260/>. `wprust install` creates the first administrator (the password is
printed once) and an MCP administrator key; the admin lives at `/<admin_path>/` from `system.json`.

Other commands: `wprust verify`, `wprust test [plugin]`, `wprust order`, `wprust plugin ...`,
`wprust media regenerate`. On a Debian/Ubuntu server, `sh deploy/install-debian.sh <domain> <email> [--tls]`
installs it as a systemd service behind nginx.

## Tests

- `cargo test --workspace` — unit tests of the core and plugins, and an integration scenario on every
  data provider (SQLite always, MariaDB when `TEST_MARIADB_DSN` is set).
- `sh tools/test-bad-plugins.sh` — eight deliberately bad plugins (unsafe code, file system, network,
  processes, environment, raw SQL, a missing capability, a missing `forbid`) that the build must refuse.
- `tools/e2e/*.mjs` — 28 browser end-to-end suites (Node.js driving headless Chrome/Edge over CDP) for
  the admin, the shop, checkout, the filter, menus, widgets, media, users and more.

## License

- The original code of WP Rust is under the **MIT license** — see [`LICENSE`](LICENSE).
  Copyright (c) 2026 Rostislav Sofronov ([realmag777](https://github.com/realmag777)).
- Some files come from other projects and keep their licenses — see
  [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md): the wp-admin styles, scripts, markup and help
  texts from [WordPress](https://wordpress.org) (GPL v2 or later), the CSS of the
  [Storefront](https://woocommerce.com/products/storefront/) theme (GPL v3 or later) and fonts under the
  SIL Open Font License. The texts of the GPL licenses are in `LICENSES/`.
- The `wprust` binary embeds the admin files, so a binary you distribute contains GPL material and
  must follow the GPL. To ship a binary under the MIT license only, replace those files with your own.
- WordPress® is a trademark of the WordPress Foundation; WooCommerce® is a trademark of Automattic.
  WP Rust is not affiliated with or endorsed by either. "WordPress on Rust" describes the idea of the
  project, not a product of the WordPress Foundation.
